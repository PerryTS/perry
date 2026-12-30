//! R-LOOP-NOPOLL-CLONE: a loop copy whose emitted blocks hold no call has no
//! back-edge GC poll.
//!
//! Every `for` (counted loops, and the for-of array record, which is a `for`
//! whose condition is `arrayRecordForBound`) reaches this wrapper once its
//! init has run. An admitted loop is lowered twice:
//!
//! ```text
//! entry:          br nopoll.fast           (or nopoll.generic, see below)
//! nopoll.generic: today's lowering of the loop, every tier, every poll;
//!                 entered at its condition with all loop state in locals
//! nopoll.fast:    the same loop again, inside a call-free-clone scope, so
//!                 `emit_gc_loop_safepoint` emits nothing
//! ```
//!
//! The proof is the EMITTED fast copy, not the HIR. After lowering it, every
//! block of the copy that holds a call (any call or invoke other than an
//! `llvm.*` intrinsic or inline asm) is CUT: each edge into it from a
//! call-free block of the copy is redirected to `nopoll.generic`, and the cut
//! block is left unreachable. The reachable fast copy therefore holds no call
//! by construction: it cannot allocate, collect, run JavaScript, or grow,
//! forward or detach a receiver. Its cold arms (an out-of-bounds typed read,
//! a record read miss, a property-get miss, a slow compare, the region
//! G-body, ...) are exactly the cut blocks; they leave the copy and the
//! generic copy runs the rest of the loop with its polls.
//!
//! # GC
//!
//! The loop poll drains this thread's own deferred collection
//! (`GC_SAFEPOINT_PENDING` is per thread; `PERRY_GC_POLL_ARMED` is only a
//! process-wide superset of it, `perry-runtime/src/gc/poll_arm.rs`). Every
//! writer of that flag is inside a call, and the fast copy makes none, so it
//! cannot arm a collection, and a deferral already pending at loop entry waits
//! exactly as it does for every call-free loop (`loop_may_allocate`): no trip
//! bound is needed. A sliced full collection moves objects only inside a step,
//! which also needs a call. The worker interrupt poll
//! (`inprocess/loop_interrupt.rs`) is placed by LLVM after optimization at
//! every final back-edge and is not affected. Typed arrays over a growable
//! SharedArrayBuffer are views: the typed-element arm sends them to its
//! runtime exit (a call), so they are always cut.
//!
//! With neither a call nor the poll's volatile load in the copy, the
//! per-element receiver work (array head, forwarded bit, length; typed-array
//! length, owner flag, data pointer) has no clobber in the loop and is
//! hoisted by LLVM.
//!
//! # Targets without polls
//!
//! A target that collects at any allocation (`helpers::any_allocation_collects`)
//! has no loop poll, so the copy has no poll to remove. What it still removes is the cold
//! arm of a plain Array read: a binding whose storage may move is tested for a
//! forwarded header at every element, and that arm calls, so LLVM reloads the
//! header per element and unrolls nothing. There the loop is split exactly
//! when it reads such a binding ([`healed_receivers`]); every other loop is
//! lowered once. The copy looks at no arming word: it has no stride count and
//! a bisection no entry test.
//!
//! The Array needs no root of its own while the copy runs. A collection of
//! this thread's heap starts inside a call, the copy makes none, and no other
//! thread collects this heap; so none can run while only an element address
//! is in a register. (The scan would find that address too: it takes a raw
//! word anywhere in a cell, or at its end, for the cell.) Both ways out,
//! `nopoll.join` and `nopoll.generic`, name the Array by its binding's slot.
//!
//! # Replay
//!
//! A cut taken mid-iteration re-runs that iteration from the generic copy's
//! condition. [`admit`] accepts only loops where that is unobservable: the
//! condition only reads; the body only reads, writes its own locals and
//! transfers control until at most one write of an outer local, after which
//! nothing else is evaluated; and when the body can write, the update is the
//! counter's increment and the counter provably holds a Number (so every cut
//! in the update's lowering needs a non-Number counter and is dead).
//!
//! A `PERRY_VERIFY_FACTS=1` build adds calls the HIR does not show: the
//! counter's int32 check carries `call void @perry_verify_facts_tick()`, and
//! every other witness is a `perry_verify_facts_*` call. If these counted as
//! calls, the update block would be cut AFTER the body wrote its outer local,
//! and the iteration would run twice (`maybe 527` for `maybe 427`). The
//! verifier's own entry points are therefore not calls here ([`verifier_leaf`]):
//! the ones codegen emits run no JavaScript, allocate nothing in the GC heap
//! and cannot arm a collection (the passing path is atomics, header reads and a
//! flag store; a failing one ends the process with `_exit(86)`). The three
//! life hooks (`perry_verify_facts_life_*`, instrumented runtime only) do
//! allocate and can collect, so they stay calls, and a copy that would be cut
//! at one is discarded whole (`cut` returns Err): a cut there could sit after
//! the body's write.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use perry_hir::{BinaryOp, CompareOp, Expr, Stmt};

use crate::expr::FnCtx;
use crate::inst::LlInst;

/// R-NOPOLL-PRIVATE: the state of a call-free copy being lowered.
///
/// The generic copy resumes from the locals' ordinary slots. A tier inside
/// the copy may keep some of them in private storage (`number_local_loop`:
/// F64 allocas and an i32 counter) and write them back only at its own
/// exits. An edge the copy leaves by from inside such a clone (a cut call
/// block, a stride look) is none of those exits, so it must pass a block that
/// writes the private values back first. The private values are the state after
/// the last whole iteration at every such edge: the replay rule (module docs)
/// puts an iteration's one outer write after everything that can leave.
pub(crate) struct NopollPrivate {
    /// Label of the generic copy.
    generic: String,
    /// Innermost first: a clone's blocks and its write-back block's label.
    clones: Vec<(Vec<usize>, String)>,
}

/// Record a clone that holds locals in private storage inside a call-free
/// copy: `preheader` (which filled the storage) and every block from `start`
/// on. `write_back` emits the stores to the ordinary slots. Nothing outside a
/// call-free copy.
pub(in crate::stmt) fn note_private_clone(
    ctx: &mut FnCtx<'_>,
    preheader: usize,
    start: usize,
    write_back: impl FnOnce(&mut FnCtx<'_>),
) {
    let Some(generic) = ctx.nopoll_private.as_ref().map(|p| p.generic.clone()) else {
        return;
    };
    let blocks: Vec<usize> = std::iter::once(preheader)
        .chain(start..ctx.func.num_blocks())
        .collect();
    let leave = ctx.new_cold_block("nopoll.leave");
    let leave_l = ctx.block_label(leave);
    let saved = std::mem::replace(&mut ctx.current_block, leave);
    write_back(ctx);
    ctx.block().br(&generic);
    ctx.current_block = saved;
    if let Some(private) = ctx.nopoll_private.as_mut() {
        private.clones.push((blocks, leave_l));
    }
}

/// Route every edge from a private clone to the generic copy through the
/// clone's write-back block. Innermost first: an inner clone's write-back
/// block belongs to the enclosing clone, whose own block it then passes.
fn route_private_exits(ctx: &mut FnCtx<'_>, private: NopollPrivate) {
    let from = HashSet::from([private.generic]);
    for (blocks, leave) in private.clones {
        for b in blocks {
            retarget(&mut ctx.func.blocks_mut()[b], &from, &leave);
        }
    }
}

type LowerRest =
    fn(&mut FnCtx<'_>, Option<&Stmt>, Option<&Expr>, Option<&Expr>, &[Stmt]) -> Result<()>;

/// `PERRY_LOOP_NOPOLL=0` lowers every loop once (A/B arm).
fn enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_LOOP_NOPOLL").ok().as_deref(),
            Some("0") | Some("off") | Some("false")
        )
    })
}

fn diag() -> bool {
    std::env::var("PERRY_LOOP_NOPOLL_DIAG").as_deref() == Ok("1")
}

/// `PERRY_LOOP_NOPOLL_WHILE=0` lowers every `while` loop once (A/B arm of
/// [`lower_while`]; `PERRY_LOOP_NOPOLL=0` turns off both).
fn while_enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        enabled()
            && !matches!(
                std::env::var("PERRY_LOOP_NOPOLL_WHILE").ok().as_deref(),
                Some("0") | Some("off") | Some("false")
            )
    })
}

/// Lower the loop after its init: once, or as a generic copy plus a
/// call-free fast copy.
pub(super) fn lower(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
    rest: LowerRest,
) -> Result<()> {
    if !enabled() || !admit(init, condition, update, body) {
        return rest(ctx, init, condition, update, body);
    }
    split(ctx, init, condition, update, body, rest, Bound::None)
}

/// R-LOOP-NOPOLL-WHILE: `while (condition) body`, as [`lower`] lowers a
/// `for`. A while loop has no update clause, so the replay rule is the body
/// rule alone ([`admit_while`]): a cut re-enters the generic copy at its
/// condition, which is where every iteration of a while loop starts.
pub(super) fn lower_while(
    ctx: &mut FnCtx<'_>,
    condition: &Expr,
    body: &[Stmt],
    rest: LowerRest,
) -> Result<()> {
    if !while_enabled() || !admit_while(condition, body) {
        return rest(ctx, None, Some(condition), None, body);
    }
    // The entry test replaces the stride count, which only a polling target has.
    let bound = if bisect_enabled() && !crate::codegen::helpers::any_allocation_collects() {
        bisection(condition, body).map(|b| Bound::Bisection(b.lo, b.hi))
    } else {
        None
    };
    split(
        ctx,
        None,
        Some(condition),
        None,
        body,
        rest,
        bound.unwrap_or(Bound::Stride),
    )
}

/// How a `while` copy bounds the back edges it runs between two looks at
/// the runtime's arming word (a `for` copy: `None`, its existing rule).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Bound {
    None,
    /// R-LOOP-NOPOLL-STRIDE: a counted look every
    /// [`super::safepoint::NOPOLL_STRIDE`] back edges. A scan target has no
    /// arming word: the same copy without the look.
    Stride,
    /// R-LOOP-BISECT: `(lo, hi)` of a bisection; an entry test, no count.
    Bisection(u32, u32),
}

/// `PERRY_LOOP_BISECT_BOUND=0`: a bisection `while` copy counts its stride
/// like any other (R-LOOP-NOPOLL-STRIDE) instead of its trip bound.
fn bisect_enabled() -> bool {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    *ON.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_LOOP_BISECT_BOUND").ok().as_deref(),
            Some("0") | Some("off") | Some("false")
        )
    })
}

/// The bindings of a loop [`bisection`] recognizes.
pub(in crate::stmt) struct Bisection {
    pub lo: u32,
    pub hi: u32,
    pub mid: u32,
    /// The `if`'s first arm is `lo = m + 1` (else it is `hi = m`).
    pub then_raises_lo: bool,
}

/// R-LOOP-BISECT: `while (lo < hi) { <lets>; if (P) lo = m + 1; else hi = m; }`
/// (either arm order) where one of the lets is `const m = (lo + hi) >>> 1`
/// (either operand order), the lets and `P` only read ([`admit_while`]
/// proved that), and nothing else in the loop writes `lo`, `hi` or `m`.
///
/// When `lo` and `hi` are integers in `[0, 2^31)` at entry (the copy's entry
/// test), every iteration that starts has `0 <= lo < hi < 2^31`, so `lo + hi`
/// is below `2^32` and `m = floor((lo + hi) / 2)` lies in `[lo, hi)`. The
/// next interval is `[m + 1, hi)` or `[lo, m)`, both of at most half the
/// length of `[lo, hi)` and again in `[0, 2^31)`. A length below `2^31`
/// reaches 0 after at most 31 halvings: at most 32 tests of the condition
/// per entry, so the copy needs no stride count.
pub(in crate::stmt) fn bisection(condition: &Expr, body: &[Stmt]) -> Option<Bisection> {
    let Expr::Compare {
        op: CompareOp::Lt,
        left,
        right,
        ..
    } = condition
    else {
        return None;
    };
    let (Expr::LocalGet(lo), Expr::LocalGet(hi)) = (left.as_ref(), right.as_ref()) else {
        return None;
    };
    let (lo, hi) = (*lo, *hi);
    if lo == hi {
        return None;
    }
    let (last, lets) = body.split_last()?;
    let is_local = |e: &Expr, id: u32| matches!(e, Expr::LocalGet(l) if *l == id);
    let is_one =
        |e: &Expr| matches!(e, Expr::Integer(1)) || matches!(e, Expr::Number(n) if *n == 1.0);
    let mut mid = None;
    for s in lets {
        let Stmt::Let { id, init, .. } = s else {
            return None;
        };
        if *id == lo || *id == hi {
            return None;
        }
        let Some(Expr::Binary {
            op: BinaryOp::UShr,
            left: sum,
            right: shift,
            ..
        }) = init
        else {
            continue;
        };
        let Expr::Binary {
            op: BinaryOp::Add,
            left: a,
            right: b,
            ..
        } = sum.as_ref()
        else {
            continue;
        };
        if is_one(shift)
            && ((is_local(a, lo) && is_local(b, hi)) || (is_local(a, hi) && is_local(b, lo)))
        {
            mid.get_or_insert(*id);
        }
    }
    let m = mid?;
    if lets
        .iter()
        .any(|s| matches!(s, Stmt::Let { init: Some(e), .. } if expr_writes(e, lo) || expr_writes(e, hi) || expr_writes(e, m)))
    {
        return None;
    }
    let Stmt::If {
        condition: test,
        then_branch,
        else_branch: Some(else_branch),
    } = last
    else {
        return None;
    };
    if expr_writes(test, lo) || expr_writes(test, hi) || expr_writes(test, m) {
        return None;
    }
    // `lo = m + 1` or `hi = m`, which binding it writes.
    let arm = |stmts: &[Stmt]| -> Option<u32> {
        let [Stmt::Expr(Expr::LocalSet(id, value))] = stmts else {
            return None;
        };
        match value.as_ref() {
            Expr::Binary {
                op: BinaryOp::Add,
                left,
                right,
                ..
            } if *id == lo && is_local(left, m) && is_one(right) => Some(lo),
            v if *id == hi && is_local(v, m) => Some(hi),
            _ => None,
        }
    };
    match (arm(then_branch)?, arm(else_branch)?) {
        (a, b) if a != b => Some(Bisection {
            lo,
            hi,
            mid: m,
            then_raises_lo: a == lo,
        }),
        _ => None,
    }
}

/// R-LOOP-BISECT's entry test ([`bisection`]): `lo` and `hi` hold integers
/// in `[0, 2^31)`, else the whole loop runs generic (nothing has run yet).
fn bisection_entry(ctx: &mut FnCtx<'_>, lo: u32, hi: u32, generic: &str) -> Result<()> {
    use crate::types::{DOUBLE, I1, I32};
    let mut ok = "true".to_string();
    for id in [lo, hi] {
        let v = crate::expr::lower_expr(ctx, &Expr::LocalGet(id))?;
        let blk = ctx.block();
        let converted = blk.fptosi(DOUBLE, &v, I32);
        let int = blk.freeze(I32, &converted);
        let back = blk.sitofp(I32, &int, DOUBLE);
        let exact = blk.fcmp("oeq", &back, &v);
        let nonnegative = blk.icmp_sge(I32, &int, "0");
        let both = blk.and(I1, &exact, &nonnegative);
        ok = blk.and(I1, &ok, &both);
    }
    let bounded = ctx.new_block("nopoll.bisect");
    let bounded_l = ctx.block_label(bounded);
    ctx.block().cond_br(&ok, &bounded_l, generic);
    ctx.current_block = bounded;
    Ok(())
}

/// R-LOOP-NOPOLL-STRIDE: whether every cycle of the copy (`fast` plus
/// `start..end`) passes a block of `ticks` (the blocks that count the
/// stride down, `safepoint::emit_stride_test`): with those blocks removed,
/// the copy's blocks form no cycle. The copy then runs at most
/// [`super::safepoint::NOPOLL_STRIDE`] back edges between two looks at the
/// arming word.
fn every_cycle_strided(
    ctx: &FnCtx<'_>,
    fast: usize,
    start: usize,
    end: usize,
    ticks: &[usize],
) -> bool {
    let blocks = ctx.func.blocks();
    let range: Vec<usize> = std::iter::once(fast).chain(start..end).collect();
    let index: HashMap<&str, usize> = range
        .iter()
        .map(|&b| (blocks[b].label.as_str(), b))
        .collect();
    let tick = |b: usize| ticks.contains(&b);
    // Iterative DFS with colors: 1 on the stack, 2 done.
    let mut color: HashMap<usize, u8> = HashMap::new();
    for &root in &range {
        if tick(root) || color.contains_key(&root) {
            continue;
        }
        let mut stack: Vec<(usize, Vec<usize>)> = Vec::new();
        let succ = |b: usize| -> Vec<usize> {
            successors(&blocks[b])
                .iter()
                .filter_map(|s| index.get(s.as_str()).copied())
                .filter(|&t| !tick(t))
                .collect()
        };
        color.insert(root, 1);
        stack.push((root, succ(root)));
        while let Some((_, next)) = stack.last_mut() {
            match next.pop() {
                Some(t) => match color.get(&t) {
                    Some(1) => return false,
                    Some(_) => {}
                    None => {
                        color.insert(t, 1);
                        let s = succ(t);
                        stack.push((t, s));
                    }
                },
                None => {
                    let (b, _) = stack.pop().expect("non-empty");
                    color.insert(b, 2);
                }
            }
        }
    }
    true
}

fn split(
    ctx: &mut FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
    rest: LowerRest,
    bound: Bound,
) -> Result<()> {
    let unpolled = crate::codegen::helpers::any_allocation_collects();
    let strided = bound == Bound::Stride;
    let counted = strided && !unpolled;
    if ctx.nopoll_clone_depth > 0 || !ctx.pending_labels.is_empty() || ctx.block().is_terminated() {
        return rest(ctx, init, condition, update, body);
    }
    // Targets without polls (module docs): no Array binding to heal, no second copy.
    if unpolled && healed_receivers(ctx, init, condition, update, body).is_empty() {
        return rest(ctx, init, condition, update, body);
    }
    let entry = ctx.current_block;
    let generic = ctx.new_cold_block("nopoll.generic");
    let fast = ctx.new_block("nopoll.fast");
    let join = ctx.new_block("nopoll.join");
    let generic_l = ctx.block_label(generic);
    let fast_l = ctx.block_label(fast);
    let join_l = ctx.block_label(join);

    // The generic copy first: whether it polls decides (on a polling target)
    // whether a fast copy has anything to remove. Its region words are
    // recorded for the fast copy (R-NOPOLL-IC); the enclosing split's keep
    // theirs and gain these.
    let outer_sites = std::mem::take(&mut ctx.nopoll_region_sites);
    ctx.current_block = generic;
    let g_start = ctx.func.num_blocks();
    let tier_loops = ctx.call_free_tier_loops;
    let saved_resumed = std::mem::replace(
        &mut ctx.nopoll_resumed_init,
        init.map(|s| std::ptr::from_ref(s) as usize),
    );
    let lowered = rest(ctx, init, condition, update, body);
    ctx.nopoll_resumed_init = saved_resumed;
    lowered?;
    // A call-free clone tier already took this loop: its fast clone holds no
    // poll and its slow clone is the only one that may. A second copy would
    // duplicate the clone and its guards for nothing.
    let tier_took = ctx.call_free_tier_loops != tier_loops;
    if !ctx.block().is_terminated() {
        ctx.block().br(&join_l);
    }
    let g_end = ctx.func.num_blocks();
    let polls = std::iter::once(generic)
        .chain(g_start..g_end)
        .any(|b| block_polls(&ctx.func.blocks()[b]));

    let mut entered = false;
    if tier_took && diag() {
        eprintln!(
            "[perry nopoll] {} fast copy skipped: clone tier",
            ctx.func.name
        );
    }
    let live = if (polls || unpolled) && !tier_took {
        healed_receivers(ctx, init, condition, update, body)
    } else {
        Vec::new()
    };
    let copied = !tier_took && if unpolled { !live.is_empty() } else { polls };
    if copied {
        ctx.current_block = fast;
        let f_start = ctx.func.num_blocks();
        ctx.nopoll_clone_depth += 1;
        let stride = counted.then(|| {
            let slot = ctx.func.alloca_entry(crate::types::I32);
            let n = super::safepoint::NOPOLL_STRIDE.to_string();
            ctx.block().store(crate::types::I32, &n, &slot);
            (slot, generic_l.clone(), Vec::new())
        });
        let saved_stride = std::mem::replace(&mut ctx.nopoll_stride, stride);
        let saved_private = ctx.nopoll_private.replace(NopollPrivate {
            generic: generic_l.clone(),
            clones: Vec::new(),
        });
        if let Bound::Bisection(lo, hi) = bound {
            bisection_entry(ctx, lo, hi, &generic_l)?;
        }
        let hoisted = hoist_typed(ctx, condition, update, body, &generic_l, strided);
        let saved = std::mem::replace(&mut ctx.nopoll_typed, hoisted.unwrap_or_default());
        let saved_live = std::mem::replace(&mut ctx.nopoll_live, live.iter().copied().collect());
        let r = rest(ctx, init, condition, update, body);
        ctx.nopoll_typed = saved;
        ctx.nopoll_live = saved_live;
        let ticks = std::mem::replace(&mut ctx.nopoll_stride, saved_stride)
            .map(|(_, _, ticks)| ticks)
            .unwrap_or_default();
        let private = std::mem::replace(&mut ctx.nopoll_private, saved_private);
        ctx.nopoll_clone_depth -= 1;
        r?;
        if !ctx.block().is_terminated() {
            ctx.block().br(&join_l);
        }
        let f_end = ctx.func.num_blocks();
        let outcome = if counted && !every_cycle_strided(ctx, fast, f_start, f_end, &ticks) {
            Err("a cycle without a stride tick".to_string())
        } else {
            cut(ctx, entry, fast, f_start, f_end, &generic_l)
        };
        entered = outcome.is_ok();
        if let Some(private) = private.filter(|_| entered) {
            route_private_exits(ctx, private);
        }
        if diag() {
            eprintln!(
                "[perry nopoll] {} fast copy {} ({} blocks)",
                ctx.func.name,
                match outcome {
                    Ok(()) => "entered".to_string(),
                    Err(why) => format!("discarded: {why}"),
                },
                f_end - f_start + 1
            );
        }
    }
    if !entered {
        ctx.current_block = fast;
        if !ctx.block().is_terminated() {
            ctx.block().unreachable();
        }
    }
    let mine = std::mem::replace(&mut ctx.nopoll_region_sites, outer_sites);
    for (sig, sites) in mine {
        ctx.nopoll_region_sites.entry(sig).or_insert(sites);
    }
    ctx.current_block = entry;
    if entered {
        // R-NOPOLL-HEAL: the copy's array bindings are healed and tested
        // live before the split; the copy reads them from their slots.
        for &id in &live {
            crate::expr::heal_holder::heal_at_entry(ctx, id, &generic_l)?;
        }
    }
    ctx.block().br(if entered { &fast_l } else { &generic_l });
    ctx.current_block = join;
    Ok(())
}

/// The copy's preheader hoist: every typed receiver `id[..]` the copy reads,
/// whose binding the loop never writes, is admitted ONCE here (owner brand of
/// its one selected kind, else the whole loop runs generic: nothing has run
/// yet) and its length and element base are loaded once. The copy holds no
/// call, so nothing can move, grow, detach or rebind the receiver while it
/// runs; views (a growable SharedArrayBuffer's included) fail the brand.
///
/// R-NOPOLL-DECLARED: in a `while` copy (`declared`), a receiver whose
/// declaration alone selects the kind (`ta_element_read::receiver_kind`) is
/// admitted the same way; its element compares then read the hoisted
/// length and base (`typed_element::try_lower_int_compare`).
fn hoist_typed(
    ctx: &mut FnCtx<'_>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
    generic: &str,
    declared: bool,
) -> Result<HashMap<u32, crate::expr::typed_element::HoistedOwner>> {
    let mut kinds: std::collections::BTreeMap<u32, Option<u8>> = Default::default();
    let mut lets = HashSet::new();
    collect_lets(body, &mut lets);
    {
        let mut visit = |e: &Expr| typed_reads(ctx, e, &mut kinds, declared);
        condition.into_iter().chain(update).for_each(&mut visit);
        stmt_exprs(body, &mut visit);
    }
    let mut out = HashMap::new();
    for (id, kind) in kinds {
        let Some(kind) = kind else { continue };
        if lets.contains(&id)
            || !ctx.locals.contains_key(&id)
            || ctx.boxed_vars.contains(&id)
            || writes_local(body, id)
            || condition
                .into_iter()
                .chain(update)
                .any(|e| expr_writes(e, id))
        {
            continue;
        }
        let boxed = crate::expr::lower_expr(ctx, &Expr::LocalGet(id))?;
        let owner = crate::expr::typed_element::emit_hoisted_owner(ctx, &boxed, kind, generic);
        out.insert(id, owner);
    }
    range_test(ctx, condition, update, body, generic, &mut out)?;
    Ok(out)
}

/// R-NOPOLL-RANGE: in a copy counting `for (..; c < end; c++)`, where neither
/// the body nor the update writes `end` and only the update writes `c`, one
/// test at entry, after the receivers are admitted, proves every value the
/// counter takes in the copy an exact integer in `[0, len)` for each admitted
/// receiver read as `id[c]`: `c` starts as an integer `>= 0`, grows by one,
/// and every read runs under `c < end <= len`. The copy holds no call, so
/// nothing writes `c`, `end` or the receiver's length meanwhile. Those reads
/// then emit no bounds test; any test failing runs the whole loop generic
/// (nothing has run yet).
fn range_test(
    ctx: &mut FnCtx<'_>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
    generic: &str,
    owners: &mut HashMap<u32, crate::expr::typed_element::HoistedOwner>,
) -> Result<()> {
    use crate::types::{DOUBLE, I1, I32};
    let (Some(condition), Some(update)) = (condition, update) else {
        return Ok(());
    };
    let Some(counter) = unit_increment(update) else {
        return Ok(());
    };
    let Expr::Compare {
        op: CompareOp::Lt,
        left,
        right: end,
        ..
    } = condition
    else {
        return Ok(());
    };
    if !matches!(left.as_ref(), Expr::LocalGet(c) if *c == counter) {
        return Ok(());
    }
    match end.as_ref() {
        Expr::LocalGet(e)
            if *e != counter && !writes_local(body, *e) && !expr_writes(update, *e) => {}
        Expr::Integer(_) | Expr::Number(_) => {}
        _ => return Ok(()),
    }
    if writes_local(body, counter) {
        return Ok(());
    }
    let mut read = std::collections::BTreeSet::new();
    {
        let mut visit = |e: &Expr| counter_reads(e, counter, &mut read);
        visit(condition);
        visit(update);
        stmt_exprs(body, &mut visit);
    }
    read.retain(|id| owners.contains_key(id));
    if read.is_empty() {
        return Ok(());
    }
    if !crate::expr::typed_element::sabotaged("r4") {
        let start = crate::expr::lower_expr(ctx, &Expr::LocalGet(counter))?;
        let end = crate::expr::lower_expr(ctx, end)?;
        let blk = ctx.block();
        let converted = blk.fptosi(DOUBLE, &start, I32);
        let index = blk.freeze(I32, &converted);
        let back = blk.sitofp(I32, &index, DOUBLE);
        let exact = blk.fcmp("oeq", &back, &start);
        let nonnegative = blk.icmp_sge(I32, &index, "0");
        let mut ok = blk.and(I1, &exact, &nonnegative);
        for id in &read {
            let len = blk.sitofp(I32, &owners[id].len, DOUBLE);
            let within = blk.fcmp("ole", &end, &len);
            ok = blk.and(I1, &ok, &within);
        }
        let ranged = ctx.new_block("nopoll.ranged");
        let ranged_l = ctx.block_label(ranged);
        ctx.block().cond_br(&ok, &ranged_l, generic);
        ctx.current_block = ranged;
    }
    for id in read {
        if let Some(owner) = owners.get_mut(&id) {
            owner.ranged = Some(counter);
        }
    }
    Ok(())
}

/// `c++`, `++c` or `c = c + 1`.
fn unit_increment(update: &Expr) -> Option<u32> {
    match update {
        Expr::Update {
            id,
            op: perry_hir::UpdateOp::Increment,
            ..
        } => Some(*id),
        Expr::LocalSet(id, value) => {
            let Expr::Binary {
                op: BinaryOp::Add,
                left,
                right,
                ..
            } = value.as_ref()
            else {
                return None;
            };
            let own = matches!(left.as_ref(), Expr::LocalGet(l) if l == id);
            let one = matches!(right.as_ref(), Expr::Integer(1))
                || matches!(right.as_ref(), Expr::Number(n) if *n == 1.0);
            (own && one).then_some(*id)
        }
        _ => None,
    }
}

/// The bindings read as `id[counter]`.
fn counter_reads(e: &Expr, counter: u32, out: &mut std::collections::BTreeSet<u32>) {
    if let Expr::IndexGet { object, index, .. } = e
        && let (Expr::LocalGet(id), Expr::LocalGet(key)) = (object.as_ref(), index.as_ref())
        && *key == counter
    {
        out.insert(*id);
    }
    perry_hir::walker::walk_expr_children(e, &mut |c: &Expr| counter_reads(c, counter, out));
}

/// R-NOPOLL-HEAL: the bindings the copy reads that the split heals and tests
/// live (`heal_holder::entry_healable`), the loop writing none of them (init
/// included) and the body declaring none.
fn healed_receivers(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
) -> Vec<u32> {
    let mut ids = std::collections::BTreeSet::new();
    {
        let mut visit = |e: &Expr| local_reads(e, &mut ids);
        condition.into_iter().chain(update).for_each(&mut visit);
        stmt_exprs(body, &mut visit);
    }
    let mut lets = HashSet::new();
    collect_lets(body, &mut lets);
    if let Some(init) = init {
        collect_lets(std::slice::from_ref(init), &mut lets);
    }
    ids.into_iter()
        .filter(|&id| {
            !lets.contains(&id)
                && !writes_local(body, id)
                && !init.is_some_and(|s| writes_local(std::slice::from_ref(s), id))
                && !condition
                    .into_iter()
                    .chain(update)
                    .any(|e| expr_writes(e, id))
                && crate::expr::heal_holder::entry_healable(ctx, id)
        })
        .collect()
}

fn local_reads(e: &Expr, out: &mut std::collections::BTreeSet<u32>) {
    if let Expr::LocalGet(id) = e {
        out.insert(*id);
    }
    perry_hir::walker::walk_expr_children(e, &mut |c: &Expr| local_reads(c, out));
}

/// `id[..]` reads with the typed-element kind each selects; `None` once two
/// sites of one binding disagree.
fn typed_reads(
    ctx: &FnCtx<'_>,
    e: &Expr,
    kinds: &mut std::collections::BTreeMap<u32, Option<u8>>,
    declared: bool,
) {
    if let Expr::IndexGet {
        object,
        element_offset,
        ..
    }
    | Expr::Uint8ArrayGet {
        array: object,
        element_offset,
        ..
    }
    | Expr::BufferIndexGet {
        buffer: object,
        element_offset,
        ..
    } = e
        && let Expr::LocalGet(id) = object.as_ref()
    {
        let kind =
            crate::expr::typed_element::binding_kind(ctx, *id, *element_offset).or_else(|| {
                declared
                    .then(|| crate::expr::ta_element_read::receiver_kind(ctx, object))
                    .flatten()
                    .filter(|k| !crate::expr::typed_element::is_bigint(*k))
            });
        let entry = kinds.entry(*id).or_insert(kind);
        if *entry != kind {
            *entry = None;
        }
    }
    perry_hir::walker::walk_expr_children(e, &mut |c: &Expr| typed_reads(ctx, c, kinds, declared));
}

/// Every expression of an admitted body (`Walk` refuses other statements).
fn stmt_exprs(stmts: &[Stmt], f: &mut dyn FnMut(&Expr)) {
    for s in stmts {
        match s {
            Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Return(Some(e), _) => f(e),
            Stmt::Let { init: Some(e), .. } => f(e),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                f(condition);
                stmt_exprs(then_branch, f);
                if let Some(b) = else_branch {
                    stmt_exprs(b, f);
                }
            }
            _ => {}
        }
    }
}

fn block_polls(block: &crate::block::LlBlock) -> bool {
    block.insts().iter().any(|inst| match inst {
        LlInst::Call { callee, .. } => callee == "js_gc_loop_safepoint",
        LlInst::Raw(s) => s.contains("@js_gc_loop_safepoint("),
        _ => false,
    })
}

/// Any call the copy could make: the rule every call-free clone scan uses
/// (`LlInst::is_gc_unsafe_call`: not an `llvm.*` intrinsic, not inline asm,
/// not the `js_shadow_slot_set` TLS store that `precise_roots` rewrites into a
/// plain root-slot store), plus raw invokes. Two more callees cannot
/// allocate, collect or run JavaScript and are not calls in the final code:
/// `js_shadow_slot_bind`, which `precise_roots` also lowers to a root-slot
/// store, and `perry_array_index_normalize_i32`, the module's own
/// `memory(none)` index helper (`expr/index_key.rs`) that LLVM inlines.
fn inst_is_call(inst: &LlInst) -> bool {
    const NOT_CALLS: [&str; 2] = ["js_shadow_slot_bind", "perry_array_index_normalize_i32"];
    let exempt = match inst {
        LlInst::Call { callee, .. } => {
            NOT_CALLS.contains(&callee.as_str()) || verifier_leaf(callee)
        }
        LlInst::Raw(s) => {
            s.matches("call ").count() == 1
                && (NOT_CALLS.iter().any(|c| s.contains(&format!("@{c}(")))
                    || raw_callee(s).is_some_and(verifier_leaf))
        }
        _ => false,
    };
    if exempt {
        return false;
    }
    if inst.is_gc_unsafe_call() {
        return true;
    }
    match inst {
        LlInst::Raw(s) => {
            let t = s.trim_start();
            (t.starts_with("invoke") || t.contains(" invoke "))
                && !t.contains(" asm ")
                && t.find('@')
                    .is_none_or(|at| !t[at + 1..].starts_with("llvm."))
        }
        _ => false,
    }
}

/// The callee of a one-call raw line.
fn raw_callee(s: &str) -> Option<&str> {
    let at = s.find("call ")?;
    let rest = &s[at..];
    let name = &rest[rest.find('@')? + 1..];
    Some(&name[..name.find('(')?])
}

/// A `perry_verify_facts_*` entry point that runs no JavaScript, allocates
/// nothing in the GC heap and cannot arm a collection: tick, init, field,
/// call, call_miss, miss, entry, record_claim, record_identity, record_array,
/// families, family_observed (`perry-runtime/src/wpfacts_check*`). The life
/// hooks are not leaves: they keep Rust-side tables and `life_dead` forces a
/// minor collection.
fn verifier_leaf(callee: &str) -> bool {
    callee.starts_with("perry_verify_facts_") && !callee.starts_with("perry_verify_facts_life_")
}

/// A call to one of the life hooks (instrumented verify builds).
fn is_life_hook(inst: &LlInst) -> bool {
    match inst {
        LlInst::Call { callee, .. } => callee.starts_with("perry_verify_facts_life_"),
        LlInst::Raw(s) => s.contains("@perry_verify_facts_life_"),
        _ => false,
    }
}

fn is_label_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '.' || c == '$' || c == '-'
}

fn raw_labels(s: &str) -> Vec<String> {
    s.split("label %")
        .skip(1)
        .map(|x| x.chars().take_while(|c| is_label_char(*c)).collect())
        .collect()
}

pub(crate) fn successors(block: &crate::block::LlBlock) -> Vec<String> {
    match block.insts().last() {
        Some(LlInst::Br { label, .. }) => vec![label.clone()],
        Some(LlInst::CondBr { t, f, .. }) => vec![t.clone(), f.clone()],
        Some(LlInst::Raw(s)) => raw_labels(s),
        _ => Vec::new(),
    }
}

fn redirect_raw(s: &str, cut: &HashSet<String>, to: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find("label %") {
        let head = at + "label %".len();
        out.push_str(&rest[..head]);
        let tail = &rest[head..];
        let len = tail
            .char_indices()
            .find(|(_, c)| !is_label_char(*c))
            .map_or(tail.len(), |(i, _)| i);
        let name = &tail[..len];
        out.push_str(if cut.contains(name) { to } else { name });
        rest = &tail[len..];
    }
    out.push_str(rest);
    out
}

/// Point every edge of `block`'s terminator into `from` at `to`.
fn retarget(block: &mut crate::block::LlBlock, from: &HashSet<String>, to: &str) {
    match block.insts_mut().last_mut() {
        Some(LlInst::Br { label, .. }) if from.contains(label.as_str()) => {
            *label = to.to_string();
        }
        Some(LlInst::CondBr { t, f, .. }) => {
            for label in [t, f] {
                if from.contains(label.as_str()) {
                    *label = to.to_string();
                }
            }
        }
        Some(LlInst::Raw(s)) if raw_labels(s).iter().any(|l| from.contains(l)) => {
            *s = redirect_raw(s, from, to);
        }
        _ => {}
    }
}

/// Cut every call block of the fast copy (`fast` plus `start..end`): its
/// call-free predecessors in the copy branch to `generic` instead. Err (nothing
/// changed, with the reason) when the copy cannot be proven call-free that way.
fn cut(
    ctx: &mut FnCtx<'_>,
    entry: usize,
    fast: usize,
    start: usize,
    end: usize,
    generic: &str,
) -> Result<(), String> {
    let range: Vec<usize> = std::iter::once(fast).chain(start..end).collect();
    let in_range: HashSet<usize> = range.iter().copied().collect();
    let blocks = ctx.func.blocks();
    let index: HashMap<&str, usize> = range
        .iter()
        .map(|&b| (blocks[b].label.as_str(), b))
        .collect();
    let calls: HashSet<usize> = range
        .iter()
        .copied()
        .filter(|&b| blocks[b].insts().iter().any(inst_is_call))
        .collect();
    if calls.is_empty() {
        return Ok(());
    }
    if calls.contains(&fast) {
        return Err("call in the entry block".into());
    }
    // A cut at a life hook could sit after the body's write: replay (module
    // docs). Only the instrumented verify variant emits these.
    if calls
        .iter()
        .any(|&b| blocks[b].insts().iter().any(is_life_hook))
    {
        return Err("a verifier life hook".into());
    }
    // The copy is a region: nothing outside it (the entry is still open)
    // jumps into it, so its only way in is `fast`.
    for (b, block) in blocks.iter().enumerate() {
        if b == entry || in_range.contains(&b) {
            continue;
        }
        if successors(block)
            .iter()
            .any(|s| index.contains_key(s.as_str()))
        {
            return Err(format!("{} jumps into the copy", block.label));
        }
    }
    let cut_labels: HashSet<String> = calls.iter().map(|&b| blocks[b].label.clone()).collect();
    // A cut block's phis would name a predecessor that no longer jumps there.
    for &b in &range {
        if calls.contains(&b) {
            continue;
        }
        for s in successors(&blocks[b]) {
            if let Some(&t) = index.get(s.as_str())
                && calls.contains(&t)
                && matches!(blocks[t].insts().first(), Some(LlInst::Phi { .. }))
            {
                let call = blocks[t].insts().iter().find(|i| inst_is_call(i));
                return Err(format!(
                    "cut block {} starts with a phi (call {:.160})",
                    blocks[t].label,
                    call.map(|c| {
                        let mut out = String::new();
                        c.render_into(&mut out);
                        out
                    })
                    .unwrap_or_default()
                ));
            }
        }
    }
    let blocks = ctx.func.blocks_mut();
    for &b in &range {
        if calls.contains(&b) {
            continue;
        }
        retarget(&mut blocks[b], &cut_labels, generic);
    }
    Ok(())
}

// ------------------------------------------------------------ admission

/// The HIR side: is replaying an iteration from its condition unobservable,
/// and is there anything for a call-free copy to run?
fn admit(
    init: Option<&Stmt>,
    condition: Option<&Expr>,
    update: Option<&Expr>,
    body: &[Stmt],
) -> bool {
    let (Some(condition), Some(update)) = (condition, update) else {
        return false;
    };
    let record = record_locals(condition, body);
    let mut walk = Walk {
        body_locals: HashSet::new(),
        allowed: record
            .map(|(s, o)| vec![s, o])
            .unwrap_or_default()
            .into_iter()
            .collect(),
        record: record.is_some(),
        written: false,
        ok: true,
    };
    walk.body_locals = per_iteration_bindings(Some(condition), body);
    walk.expr(condition);
    if walk.written || !walk.ok {
        return false;
    }
    walk.stmts(body);
    if !walk.ok {
        return false;
    }
    let Some(counter) = counter_update(update) else {
        return false;
    };
    if !walk.written {
        return true;
    }
    // The body can write: the update must have no live cut.
    counter_is_number(init, counter)
        && !writes_local(body, counter)
        && !expr_writes(condition, counter)
}

/// [`admit`] for a `while`: the condition only reads, and the body only
/// reads, writes its own locals and transfers control until at most one
/// write of an outer local, after which nothing else is evaluated. The next
/// thing a while loop evaluates after its body is its condition, the
/// generic copy's entry, so a cut anywhere replays nothing that ran.
fn admit_while(condition: &Expr, body: &[Stmt]) -> bool {
    let mut walk = Walk {
        body_locals: per_iteration_bindings(Some(condition), body),
        allowed: HashSet::new(),
        record: false,
        written: false,
        ok: true,
    };
    walk.expr(condition);
    if walk.written || !walk.ok {
        return false;
    }
    walk.stmts(body);
    walk.ok
}

/// The for-of record's bookkeeping locals (completion state, step output):
/// the generic copy's head re-establishes both.
fn record_locals(condition: &Expr, body: &[Stmt]) -> Option<(u32, u32)> {
    let Expr::Compare {
        op: CompareOp::Lt,
        right,
        ..
    } = condition
    else {
        return None;
    };
    let Expr::NativeMethodCall {
        module,
        method,
        args,
        ..
    } = right.as_ref()
    else {
        return None;
    };
    if module != "__perry_runtime" || method != "arrayRecordForBound" || args.len() != 5 {
        return None;
    }
    let Expr::LocalSet(state, _) = &args[4] else {
        return None;
    };
    let Some(Stmt::Expr(Expr::LocalSet(output, value))) = body.first() else {
        return None;
    };
    match value.as_ref() {
        Expr::NativeMethodCall { module, method, .. }
            if module == "__perry_runtime" && method == "arrayRecordForValue" =>
        {
            Some((*state, *output))
        }
        _ => None,
    }
}

/// The counter an update steps: `i++`, `++i`, `i += k` / `i = i + k` with a
/// numeric literal `k`, or the record's `arrayRecordForUpdate(mode, i++)`.
fn counter_update(update: &Expr) -> Option<u32> {
    match update {
        Expr::Update { id, .. } => Some(*id),
        Expr::LocalSet(id, value) => match value.as_ref() {
            Expr::Binary {
                op: BinaryOp::Add,
                left,
                right,
                ..
            } if matches!(left.as_ref(), Expr::LocalGet(l) if l == id)
                && matches!(right.as_ref(), Expr::Integer(_) | Expr::Number(_)) =>
            {
                Some(*id)
            }
            _ => None,
        },
        Expr::NativeMethodCall {
            module,
            method,
            args,
            ..
        } if module == "__perry_runtime" && method == "arrayRecordForUpdate" && args.len() == 2 => {
            counter_update(&args[1])
        }
        _ => None,
    }
}

/// The counter starts as a Number: a numeric literal, or the record's
/// `arrayRecordIndex(0)`.
fn counter_is_number(init: Option<&Stmt>, counter: u32) -> bool {
    let Some(Stmt::Let {
        id,
        init: Some(value),
        ..
    }) = init
    else {
        return false;
    };
    if *id != counter {
        return false;
    }
    match value {
        Expr::Integer(_) | Expr::Number(_) => true,
        Expr::NativeMethodCall {
            module,
            method,
            args,
            ..
        } => {
            module == "__perry_runtime"
                && method == "arrayRecordIndex"
                && matches!(args.as_slice(), [Expr::Integer(_) | Expr::Number(_)])
        }
        _ => false,
    }
}

fn expr_writes(e: &Expr, id: u32) -> bool {
    let hit = match e {
        Expr::LocalSet(l, _) => *l == id,
        Expr::Update { id: l, .. } => *l == id,
        _ => false,
    };
    if hit {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(e, &mut |c: &Expr| {
        if !found && expr_writes(c, id) {
            found = true;
        }
    });
    found
}

fn writes_local(stmts: &[Stmt], id: u32) -> bool {
    stmts.iter().any(|s| match s {
        Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Return(Some(e), _) => expr_writes(e, id),
        Stmt::Let { id: l, init, .. } => {
            *l == id || init.as_ref().is_some_and(|e| expr_writes(e, id))
        }
        Stmt::If {
            condition,
            then_branch,
            else_branch,
        } => {
            expr_writes(condition, id)
                || writes_local(then_branch, id)
                || else_branch.as_ref().is_some_and(|b| writes_local(b, id))
        }
        Stmt::Return(None, _) | Stmt::Break | Stmt::Continue => false,
        // Anything else is refused by the walk anyway.
        _ => true,
    })
}

fn collect_lets(stmts: &[Stmt], out: &mut HashSet<u32>) {
    for s in stmts {
        match s {
            Stmt::Let { id, .. } => {
                out.insert(*id);
            }
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                collect_lets(then_branch, out);
                if let Some(b) = else_branch {
                    collect_lets(b, out);
                }
            }
            _ => {}
        }
    }
}

/// Evaluation-order walk: reads, then at most one outer write, then nothing.
struct Walk {
    body_locals: HashSet<u32>,
    allowed: HashSet<u32>,
    record: bool,
    written: bool,
    ok: bool,
}

impl Walk {
    fn local_write(&mut self, id: u32) {
        if self.written {
            self.ok = false;
        } else if !(self.body_locals.contains(&id) || self.allowed.contains(&id)) {
            self.written = true;
        }
    }

    fn expr(&mut self, e: &Expr) {
        if !self.ok {
            return;
        }
        if self.written {
            // Nothing may be evaluated after the write: a cut there would
            // replay it.
            self.ok = false;
            return;
        }
        match e {
            Expr::LocalSet(id, value) => {
                self.expr(value);
                if self.ok {
                    self.local_write(*id);
                }
            }
            Expr::Update { id, .. } => self.local_write(*id),
            Expr::Undefined
            | Expr::Null
            | Expr::Bool(_)
            | Expr::Number(_)
            | Expr::Integer(_)
            | Expr::String(_)
            | Expr::WtfString(_)
            | Expr::LocalGet(_) => {}
            Expr::PropertyGet { .. }
            | Expr::IndexGet { .. }
            | Expr::Binary { .. }
            | Expr::Unary { .. }
            | Expr::Compare { .. }
            | Expr::Logical { .. }
            | Expr::Conditional { .. }
            | Expr::TypeOf(_)
            | Expr::Void(_)
            | Expr::MathFloor(_)
            | Expr::MathTrunc(_)
            | Expr::MathAbs(_)
            | Expr::MathMin(_)
            | Expr::MathMax(_)
            | Expr::MathImul(..)
            | Expr::Uint8ArrayLength(_)
            | Expr::Uint8ArrayGet { .. }
            | Expr::BufferIndexGet { .. } => self.children(e),
            Expr::NativeMethodCall { module, method, .. }
                if self.record
                    && module == "__perry_runtime"
                    && method.starts_with("arrayRecord") =>
            {
                self.children(e)
            }
            _ => self.ok = false,
        }
    }

    fn children(&mut self, e: &Expr) {
        perry_hir::walker::walk_expr_children(e, &mut |c: &Expr| self.expr(c));
    }

    fn stmts(&mut self, stmts: &[Stmt]) {
        for s in stmts {
            if !self.ok {
                return;
            }
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        match s {
            Stmt::Let { id, init, .. } => {
                if let Some(e) = init {
                    self.expr(e);
                } else if self.written {
                    self.ok = false;
                }
                // A binding not given afresh by every iteration (a `var`)
                // is an outer local: its declaration writes it.
                if self.ok && !self.body_locals.contains(id) {
                    self.local_write(*id);
                }
            }
            Stmt::Expr(e) => self.expr(e),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition);
                let before = self.written;
                self.stmts(then_branch);
                let after_then = self.written;
                self.written = before;
                if let Some(b) = else_branch {
                    self.stmts(b);
                }
                self.written |= after_then;
            }
            Stmt::Return(value, _) => {
                if self.written {
                    self.ok = false;
                } else if let Some(e) = value {
                    self.expr(e);
                }
            }
            Stmt::Break | Stmt::Continue => {
                if self.written {
                    self.ok = false;
                }
            }
            _ => self.ok = false,
        }
    }
}

/// The bindings a replayed iteration gives the same value again, so writing
/// them before a cut or side exit is unobservable: every `let`/`const` the
/// body declares, and a binding not known lexical (a `var`, for-of's element,
/// a compiler temporary) whose `Let` stands at the top level of the body, has
/// an initializer, and is not mentioned by anything the iteration evaluates
/// before it (the condition, an earlier statement, its own initializer). Any
/// other binding keeps its value between iterations.
pub(in crate::stmt) fn per_iteration_bindings(
    condition: Option<&Expr>,
    body: &[Stmt],
) -> HashSet<u32> {
    fn lexical(stmts: &[Stmt], out: &mut HashSet<u32>) {
        for s in stmts {
            match s {
                Stmt::Let {
                    id, lexical: true, ..
                } => {
                    out.insert(*id);
                }
                Stmt::If {
                    then_branch,
                    else_branch,
                    ..
                } => {
                    lexical(then_branch, out);
                    if let Some(b) = else_branch {
                        lexical(b, out);
                    }
                }
                Stmt::Labeled { body, .. } => lexical(std::slice::from_ref(body.as_ref()), out),
                _ => {}
            }
        }
    }
    fn mentions(e: &Expr, out: &mut HashSet<u32>) {
        match e {
            Expr::LocalGet(id) | Expr::Update { id, .. } => {
                out.insert(*id);
            }
            Expr::LocalSet(id, _) => {
                out.insert(*id);
            }
            _ => {}
        }
        perry_hir::walker::walk_expr_children(e, &mut |c: &Expr| mentions(c, out));
    }
    /// False for a statement whose mentions this does not enumerate.
    fn stmt_mentions(s: &Stmt, out: &mut HashSet<u32>) -> bool {
        match s {
            Stmt::Let { id, init, .. } => {
                out.insert(*id);
                if let Some(e) = init {
                    mentions(e, out);
                }
                true
            }
            Stmt::Expr(e) | Stmt::Throw(e) | Stmt::Return(Some(e), _) => {
                mentions(e, out);
                true
            }
            Stmt::Return(None, _) | Stmt::Break | Stmt::Continue => true,
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                mentions(condition, out);
                then_branch.iter().all(|s| stmt_mentions(s, out))
                    && else_branch
                        .as_ref()
                        .is_none_or(|b| b.iter().all(|s| stmt_mentions(s, out)))
            }
            Stmt::Labeled { body, .. } => stmt_mentions(body, out),
            _ => false,
        }
    }
    let mut fresh = HashSet::new();
    lexical(body, &mut fresh);
    let mut mentioned = HashSet::new();
    if let Some(c) = condition {
        mentions(c, &mut mentioned);
    }
    for s in body {
        if let Stmt::Let {
            id,
            init: Some(init),
            lexical: false,
            ..
        } = s
        {
            mentions(init, &mut mentioned);
            if !mentioned.contains(id) {
                fresh.insert(*id);
            }
            mentioned.insert(*id);
        } else if !stmt_mentions(s, &mut mentioned) {
            break;
        }
    }
    fresh
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(callee: &str) -> LlInst {
        LlInst::Call {
            dst: None,
            ret: crate::types::VOID,
            callee: callee.to_string(),
            args: Vec::new(),
            cconv: None,
            gc_leaf: false,
            no_inline: false,
            cold: false,
            frame: None,
        }
    }

    /// A verify build's fast copy is not cut at the counter's check (the
    /// update block, after the body's write): the verifier's own leaf entry
    /// points are not calls, in both instruction forms.
    #[test]
    fn the_verifiers_leaf_entry_points_are_not_calls() {
        for name in [
            "perry_verify_facts_tick",
            "perry_verify_facts_field",
            "perry_verify_facts_call",
            "perry_verify_facts_call_miss",
            "perry_verify_facts_miss",
            "perry_verify_facts_entry",
            "perry_verify_facts_record_claim",
            "perry_verify_facts_record_identity",
            "perry_verify_facts_record_array",
            "perry_verify_facts_families",
            "perry_verify_facts_family_observed",
        ] {
            assert!(!inst_is_call(&call(name)), "{name}");
            let raw = LlInst::Raw(format!("  call void @{name}()"));
            assert!(!inst_is_call(&raw), "{name} raw");
        }
    }

    /// The life hooks allocate and can collect; everything else stays a call.
    #[test]
    fn the_life_hooks_and_the_runtime_stay_calls() {
        for name in [
            "perry_verify_facts_life_dead",
            "perry_verify_facts_life_arg",
            "perry_verify_facts_life_arg_dead",
            "js_array_push_f64",
            "perry_wpfacts_check_miss",
        ] {
            assert!(inst_is_call(&call(name)), "{name}");
            let raw = LlInst::Raw(format!("  %r = call i64 @{name}(i64 1)"));
            assert!(inst_is_call(&raw), "{name} raw");
        }
        assert!(is_life_hook(&call("perry_verify_facts_life_dead")));
        assert!(!is_life_hook(&call("perry_verify_facts_tick")));
        // A raw line with a second call is still a call.
        let two = LlInst::Raw(
            "  call void @perry_verify_facts_tick() ; call void @js_gc_collect()".to_string(),
        );
        assert!(inst_is_call(&two));
    }
}

#[cfg(test)]
#[path = "nopoll_while_tests.rs"]
mod while_tests;
