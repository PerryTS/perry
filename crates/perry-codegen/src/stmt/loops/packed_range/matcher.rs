//! Matching a `for` loop to the packed f64 range shape.

use super::*;
use crate::stmt::stable_packed_accumulator::ProvenReads;

/// #6011: cap on the |constant offset| accepted in `arr[i ± c]` accesses by
/// the range-preguarded packed-f64 loop matcher.
pub(super) const PACKED_F64_RANGE_LOOP_MAX_OFFSET: i64 = 64;

#[derive(Clone, Copy)]
pub(super) enum PackedF64RangeLoopBound {
    /// `i < <integer literal>`.
    Constant(i64),
    /// `i < b` where `b` is a loop-invariant plain local or module global.
    Local(u32),
}

#[derive(Clone)]
pub(in crate::stmt) struct PackedF64RangeArrayAccess {
    pub(in crate::stmt) array_id: u32,
    /// Counter-relative accesses: smallest / largest constant offset `c` over
    /// all `arr[i ± c]` accesses.
    pub(in crate::stmt) counter: Option<(i32, i32)>,
    /// Merged static index windows `(lo, hi)` over masked accesses
    /// (`arr[e & K]`, `arr[K1 + (e >>> k & K2)]`, … — see
    /// `collectors::static_index_window`). Dense mode only.
    pub(in crate::stmt) stat: Option<(i64, i64)>,
    /// #9253: at least one access used an AFFINE index — an integer-producing
    /// expression over the counter and loop-invariant integer locals, such as
    /// `a[i * size + k]`. Such an index has no compile-time window, so the
    /// entry guard proves only the receiver (shape / raw-f64 packedness /
    /// integrity) and each read pays an inline `icmp ult idx, len` with a side
    /// exit. Classic mode only: dense mode's loads carry no side exit.
    pub(in crate::stmt) affine: bool,
    /// The affine index trees themselves, recorded so the entry guard can try
    /// to prove the loop's whole index WINDOW: a tree linear in the counter
    /// takes its extremes at the loop's endpoints, so two preheader
    /// evaluations (counter = start, counter = bound - 1) bound every index
    /// the loop touches, and one unsigned compare each against the length
    /// licenses bounds-free raw loads in the clone. #9318's magnitude bound
    /// makes the preheader evaluations wrap-free by construction.
    pub(in crate::stmt) affine_exprs: Vec<perry_hir::Expr>,
    pub(in crate::stmt) written: bool,
}

pub(super) struct PackedF64RangeLoop {
    pub(super) counter_id: u32,
    /// Loop-entry counter value (`let i = <start>`), proven in `0..=i32::MAX`.
    pub(super) start: i64,
    pub(super) bound: PackedF64RangeLoopBound,
    /// Per-array access windows, ordered by array local id (deterministic).
    pub(super) arrays: Vec<PackedF64RangeArrayAccess>,
    /// True for the read-only masked-index mode: the body may hold several
    /// scalar statements and statically-windowed (`e & K`-shaped) reads, the
    /// entry guard is the DENSE variant (window must be hole-free), and the
    /// fast loop's loads carry no hole check and no side exit (a
    /// mid-iteration side exit could double-apply earlier statement effects
    /// on re-execution).
    pub(super) dense: bool,
    /// #10743: the body the GUARDED CLONES are lowered from, when it is not
    /// the body as written. Set only by the compound-assignment alias fold
    /// (`packed_f64_range_loop_compound_alias_fold`); `None` means both
    /// clones lower the same statements. The slow clone always lowers the
    /// original body, so a failed guard executes the specified evaluation
    /// order.
    pub(super) fast_body: Option<Vec<Stmt>>,
    /// The locals the body was judged with as Numbers
    /// ([`clone_body::CloneScope::numbers`]): what the preheader must test.
    pub(super) numbers: std::collections::BTreeSet<u32>,
    /// The body needs none of those tests: a copy that tests only its arrays
    /// (the typed-array tiers) may run it too.
    pub(super) proven_without_number_tests: bool,
}

/// #6011: range-preguarded packed-f64 versioned loop.
///
/// Matches `for (let i = k0; i < B; i++) <single statement>` where `B` is an
/// integer literal or a loop-invariant local/module-global, and every array
/// access in the body is `a[i]` / `a[i ± c]` (|c| ≤ 64) on eligible
/// number-array locals. Unlike `match_packed_f64_versioned_loop` the bound
/// is NOT `arr.length`, so bounds cannot be proven per-array statically —
/// instead a runtime guard validates the whole static index window
/// `[k0 + min_offset, B + max_offset)` against each array's length at loop
/// entry (hole-tolerantly: `new Array(n)` slots start as TAG_HOLE).
///
/// The body is restricted to ONE statement whose only side effect (a tracked
/// array store, or a scalar `LocalSet`/`Update`) completes after every
/// potential side exit (hole-checked loads / the store's numeric-RHS check),
/// so a side exit into the slow loop re-executes the current iteration
/// without duplicating effects.
/// Diagnostic twin of [`packed_loop_reject`] for the #6011 range matcher.
///
/// Same reasoning: the admission decision is a chain of independent
/// conditions, and when a loop unexpectedly stays on the generic path there is
/// no way to tell WHICH one declined it by reading the code. #9204 gave the
/// versioned matcher this treatment after three attempts on #9151 each guessed
/// a different gate; the range matcher had no equivalent, so #9248 guessed too
/// — and widened a predicate that was never the thing rejecting the loop.
pub(super) fn range_loop_reject(reason: &'static str) -> Option<PackedF64RangeLoop> {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var("PERRY_PACKED_LOOP_TRACE").as_deref() == Ok("1")) {
        eprintln!("[range-loop] rejected: {reason}");
    }
    None
}

/// Positive twin of [`range_loop_reject`]: the decline traces say which gate
/// said no, and nothing said yes. A fixture that claims to exercise a guarded
/// fast path needs to be able to show it REACHED it — #10746 shipped a GC
/// stress whose fixtures were all declined at `body_not_admissible` before the
/// guard under test ever ran, and the traces available at the time could not
/// have revealed that.
fn range_loop_trace(what: &str) {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var("PERRY_PACKED_LOOP_TRACE").as_deref() == Ok("1")) {
        eprintln!("[range-loop] admitted: {what}");
    }
}

/// The walks are structural: they name the tested windows and order the side
/// effects. That the rest of the body keeps what the entry guard
/// proved is [`clone_body`]'s question, asked for the exact copy the lowering
/// emits (same accumulators, same element bindings).
///
/// Returns the locals judged as Numbers.
fn clone_body_is_proven(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    counter_id: u32,
    accesses: &std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
) -> Option<std::collections::BTreeSet<u32>> {
    let arrays: std::collections::BTreeSet<u32> = accesses.keys().copied().collect();
    let numbers = clone_body::clone_numbers(
        ctx,
        body,
        &arrays,
        counter_id,
        ProvenReads {
            offset_reads_inlined: true,
            masked_reads_validated: accesses.values().any(|a| a.stat.is_some()),
            affine_reads: accesses.values().any(|a| a.affine),
            foreign_reads_tested: false,
        },
    );
    let proven = range_body_is_proven_with(ctx, body, counter_id, &arrays, &numbers);
    if !proven && !accesses.is_empty() {
        clone_body::trace_unproven(ctx, "range", counter_id);
    }
    proven.then_some(numbers)
}

fn range_body_is_proven_with(
    ctx: &FnCtx<'_>,
    body: &[Stmt],
    counter_id: u32,
    arrays: &std::collections::BTreeSet<u32>,
    numbers: &std::collections::BTreeSet<u32>,
) -> bool {
    let scope = clone_body::CloneScope {
        arrays,
        counter: Some(counter_id),
        length_of: &[],
        numbers,
    };
    clone_body::statements_are_proven(ctx, body, &scope)
}

pub(super) fn match_packed_f64_range_loop(
    ctx: &FnCtx<'_>,
    init: Option<&Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
) -> Option<PackedF64RangeLoop> {
    use perry_hir::{CompareOp, Expr, UpdateOp};
    if !ctx.pending_labels.is_empty() {
        return range_loop_reject("pending_labels");
    }
    let (counter_id, start) = match init? {
        Stmt::Let {
            id,
            init: Some(init_expr),
            ..
        } => {
            let start = match init_expr {
                Expr::Integer(n) => *n,
                Expr::Number(n) if n.is_finite() && n.fract() == 0.0 => *n as i64,
                _ => return range_loop_reject("init_not_integer_literal"),
            };
            (*id, start)
        }
        _ => return range_loop_reject("init_not_a_let"),
    };
    if !(0..=i64::from(i32::MAX)).contains(&start) {
        return range_loop_reject("start_out_of_i32_range");
    }
    let (op, left, right) = match condition? {
        Expr::Compare {
            op, left, right, ..
        } => (*op, left.as_ref(), right.as_ref()),
        _ => return range_loop_reject("condition_not_compare"),
    };
    if !matches!(op, CompareOp::Lt) || !matches!(left, Expr::LocalGet(id) if *id == counter_id) {
        return range_loop_reject("compare_not_lt_on_counter");
    }
    let bound = match right {
        // Cap constants at i32::MAX - 64 so `bound + max_offset` cannot
        // overflow the guard's i32 argument.
        Expr::Integer(k)
            if (0..=i64::from(i32::MAX) - PACKED_F64_RANGE_LOOP_MAX_OFFSET).contains(k) =>
        {
            PackedF64RangeLoopBound::Constant(*k)
        }
        Expr::LocalGet(bound_id) if *bound_id != counter_id => {
            // Boxed bounds live behind a closure cell the once-per-entry load
            // below does not model. Plain locals AND module globals are fine:
            // the body walk rejects every call/await/closure, so nothing can
            // mutate the global mid-loop, and direct writes to `bound_id` in
            // cond/update/body are rejected by the invariance walker.
            if ctx.boxed_vars.contains(bound_id) {
                return range_loop_reject("bound_local_boxed");
            }
            // Repsel Phase 1: canonical-i32 bounds read through `LocalGet`
            // (materialized from the i32 slot) — accessible storage.
            if !ctx.locals.contains_key(bound_id)
                && !ctx.local_slot_reps.contains_key(bound_id)
                && !ctx.module_globals.contains_key(bound_id)
            {
                return range_loop_reject("bound_local_not_addressable");
            }
            if !local_bound_is_loop_invariant(condition?, update, body, *bound_id) {
                return range_loop_reject("bound_not_loop_invariant");
            }
            PackedF64RangeLoopBound::Local(*bound_id)
        }
        _ => return range_loop_reject("bound_shape_unsupported"),
    };
    if !matches!(
        update?,
        Expr::Update {
            id,
            op: UpdateOp::Increment,
            ..
        } if *id == counter_id
    ) {
        return range_loop_reject("update_not_counter_increment");
    }
    // Repsel Phase 1: canonical-i32 counters qualify — they already own the
    // shared i32 slot the versioned copies read, and the `Update`/`LocalGet`
    // lowerings maintain it.
    if !(ctx.locals.contains_key(&counter_id) || ctx.local_slot_reps.contains_key(&counter_id))
        || crate::expr::int64_local::is_slot(ctx, counter_id)
        || ctx.boxed_vars.contains(&counter_id)
        || !ctx.integer_locals.contains(&counter_id)
        || !loop_counter_bounds_are_safe(ctx, counter_id, update, body)
        || !loop_counter_entry_i32_range_is_safe(init, counter_id)
    {
        return range_loop_reject("counter_not_integer");
    }

    let bound_local = match bound {
        PackedF64RangeLoopBound::Local(b) => Some(b),
        PackedF64RangeLoopBound::Constant(_) => None,
    };
    let mut accesses: std::collections::BTreeMap<u32, PackedF64RangeArrayAccess> =
        std::collections::BTreeMap::new();
    // #9253: a leaf of an affine index (`a[i * size + k]`) is admissible when
    // it is an integer-valued local that the loop body never writes. The
    // counter is handled by the recogniser itself. Invariance is required
    // because the fast clone recomputes the index in i64 from the leaves'
    // slots: a leaf written mid-body would make the recomputation and the
    // source expression disagree.
    let affine_leaf_ok = |id: u32| -> bool {
        // The lowering materialises each leaf from its shared i32 shadow, so
        // require that shadow HERE. Matcher and lowering must admit exactly
        // the same shapes: admitting one the lowering declines emits a helper
        // call, and the clone's call-free scan then discards the whole clone
        // (the #9259 cascade).
        ctx.integer_locals.contains(&id)
            && ctx.i32_counter_slots.contains_key(&id)
            && !stmts_mutate_local(body, id)
            && !ctx.boxed_vars.contains(&id)
            && !ctx.closure_captures.contains_key(&id)
    };
    let mut fast_body: Option<Vec<Stmt>> = None;
    let dense = if packed_f64_range_loop_body_collect(
        body,
        counter_id,
        bound_local,
        &mut accesses,
        Some(&affine_leaf_ok),
    ) && clone_body_is_proven(ctx, body, counter_id, &accesses).is_some()
    {
        false
    } else if let Some(folded) = packed_f64_range_loop_compound_alias_fold(body).filter(|folded| {
        // #10743: `a[i] += 1` is three statements only because of its
        // spec-mandated alias temporaries. Retry the CLASSIC walk on the
        // folded statement; everything else about the tier is unchanged.
        accesses.clear();
        packed_f64_range_loop_body_collect(
            folded,
            counter_id,
            bound_local,
            &mut accesses,
            Some(&affine_leaf_ok),
        ) && clone_body_is_proven(ctx, folded, counter_id, &accesses).is_some()
    }) {
        range_loop_trace("compound_assign_alias_fold");
        fast_body = Some(folded);
        false
    } else {
        // The classic shape (one statement, counter-offset indices, stores
        // allowed, hole-tolerant with side exits) didn't match. Try the
        // read-only DENSE mode: several scalar statements, masked
        // statically-windowed indices, no stores, no side exits.
        accesses.clear();
        let mut pending_accumulators = std::collections::BTreeSet::new();
        if !packed_f64_range_loop_dense_body_collect(
            ctx,
            body,
            counter_id,
            bound_local,
            &mut accesses,
            &mut pending_accumulators,
        ) {
            // #10718: `a[i] += x; s += a[i]` reaches here as alias `Let`s
            // followed by the store, so the store's receiver is the alias,
            // not a tracked array. Fold every compound-assign alias run into
            // the statement it was minted for (the same fold the classic
            // walk retries with, generalised to several statements) and
            // retry the dense walk on the folded body. The folded body is
            // what the guarded clones lower; the slow clone keeps the
            // statements as written.
            accesses.clear();
            pending_accumulators.clear();
            let folded = packed_f64_range_loop_compound_alias_fold_all(body).filter(|folded| {
                packed_f64_range_loop_dense_body_collect(
                    ctx,
                    folded,
                    counter_id,
                    bound_local,
                    &mut accesses,
                    &mut pending_accumulators,
                )
            });
            let Some(folded) = folded else {
                return range_loop_reject("body_not_admissible");
            };
            range_loop_trace("dense_compound_assign_alias_fold");
            fast_body = Some(folded);
        }
        let collected_body: &[Stmt] = fast_body.as_deref().unwrap_or(body);
        if !pending_accumulators.is_empty() {
            // The peel above assumed each pending local numeric; that holds
            // only if the lowering will actually admit it (entry tag check +
            // numeric-preserving writes). Verify with the SAME collector and
            // the SAME array selection `emit_range_loop_accumulator_admission`
            // uses -- if the two disagree, the clone would contain a dynamic
            // `+` (a collecting call) under facts that forbid one.
            //
            // The verification passes exactly the arguments the lowering's
            // `emit_range_loop_accumulator_admission` derives (the whole guarded array set and the
            // same masked/affine flags), so the two cannot disagree.
            let array_ids: std::collections::BTreeSet<u32> = accesses.keys().copied().collect();
            let masked_reads_validated = accesses.values().any(|a| a.stat.is_some());
            let affine_reads = accesses.values().any(|a| a.affine);
            let admitted = super::stable_packed_accumulator::collect_numeric_accumulators(
                ctx,
                collected_body,
                &array_ids,
                counter_id,
                ProvenReads {
                    offset_reads_inlined: true,
                    masked_reads_validated,
                    affine_reads,
                    foreign_reads_tested: false,
                },
            );
            if !pending_accumulators.iter().all(|id| admitted.contains(id)) {
                return range_loop_reject("accumulator_not_provable");
            }
        }
        true
    };
    // The walkers admit `this.P` reads structurally. Only a proven raw-f64
    // lane is a plain load; anything else could run a getter, which in the
    // classic tier would re-run when a hole side-exits to the slow copy.
    if !body_this_reads_are_raw_f64(ctx, fast_body.as_deref().unwrap_or(body)) {
        return range_loop_reject("this_read_not_raw_f64");
    }
    if accesses.is_empty() {
        // No tracked array access — nothing for the versioned loop to win.
        return range_loop_reject("no_tracked_array_access");
    }
    for access in accesses.values() {
        let arr_id = access.array_id;
        // Written arrays keep the full fact-graph eligibility (below). Reads
        // only need a declared number-array binding in addressable storage:
        // the range guard re-validates the ACTUAL runtime array — plain-array
        // shape, raw-f64 packedness, frozen/descriptor/prototype state, and
        // the whole index window — at loop entry, and the matched body admits
        // no store/call/closure/await, so nothing can reshape the array (even
        // through an alias) between the guard and the last iteration. In
        // particular this must NOT consult the materialization-hazard /
        // array-kind facts: `mark_unknown_call_escape` blanket-hazards every
        // function-local tracked array when the function contains ANY call
        // (e.g. a `console.log` after the loop), which would keep every
        // locally-built lookup table (`const S: number[] = new Array(1024)`
        // + fill loop — the Blowfish S-box shape) off the fast path forever.
        // A wrong static hint costs one failed guard → slow loop, never
        // correctness.
        if access.written {
            if dense {
                // Dense written arrays take the READ rule (addressable, not
                // scalar-replaced) rather than the full fact-graph
                // eligibility: the same `mark_unknown_call_escape` blanket
                // hazard the comment above describes fires for the
                // `new Array(n).fill(0)` CONSTRUCTION calls of a locally
                // built buffer, which would keep every such array off the
                // store tier forever. The dense guard re-validates the ACTUAL
                // runtime array at loop entry — plain shape, raw-f64
                // packedness, integrity flags, the whole hole-free window —
                // and the matched body admits no call/closure/await, so no
                // alias can reshape it mid-loop; a store the matcher admitted
                // writes a genuine double into a validated slot, preserving
                // every guarded property. A wrong static hint costs one
                // failed guard -> slow loop, never correctness. Classic
                // (hole-tolerant) written arrays keep the full eligibility.
                if !packed_loop_array_binding_storage_is_addressable(ctx, arr_id)
                    || ctx.scalar_replaced_arrays.contains_key(&arr_id)
                {
                    return range_loop_reject("dense_written_not_addressable");
                }
            } else if !packed_loop_array_binding_is_eligible(ctx, arr_id)
                && !written_untyped_binding_is_guardable(ctx, arr_id)
            {
                return range_loop_reject("written_binding_not_eligible");
            }
        } else if !packed_loop_array_binding_storage_is_addressable(ctx, arr_id)
            || ctx.scalar_replaced_arrays.contains_key(&arr_id)
        {
            return range_loop_reject("read_binding_not_addressable");
        }
        // The guard takes i32 window endpoints; make sure `start + offset`
        // still fits (bound-side overflow is prevented by the constant cap /
        // runtime bound range check).
        if let Some((min_offset, max_offset)) = access.counter {
            let min_idx = start + i64::from(min_offset);
            let max_base = start + i64::from(max_offset);
            if !(i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&min_idx)
                || !(i64::from(i32::MIN)..=i64::from(i32::MAX)).contains(&max_base)
            {
                return range_loop_reject("counter_window_out_of_i32");
            }
        }
        if let Some((lo, hi)) = access.stat {
            // `hi + 1` must fit the guard's i32 `max_idx_exclusive` argument.
            if lo < 0 || hi >= i64::from(i32::MAX) {
                return range_loop_reject("static_window_out_of_i32");
            }
        }
        if access.counter.is_none() && access.stat.is_none() && !access.affine {
            return range_loop_reject("access_has_no_window");
        }
        // #9253: an affine index has no compile-time window by construction,
        // so its entry guard proves the RECEIVER only and each read pays an
        // inline bounds check with a side exit. Dense mode's loads have no
        // side exit, so the two are mutually exclusive; the matcher only ever
        // sets `affine` on the classic path, and this makes that explicit
        // rather than implicit in which caller passed the leaf predicate.
        if access.affine && dense {
            return range_loop_reject("affine_index_in_dense_mode");
        }
        if access.affine && access.written {
            // A store through an affine index would need the side exit to be
            // replay-safe, which the classic mode only guarantees for a single
            // statement whose one side effect happens last. Reads only.
            return range_loop_reject("affine_index_store");
        }
        if access.written {
            // Dense written arrays need only the declared number[]-ness: the
            // static fact set `packed_f64_eligible_for_guarded_store` consults
            // (PackedF64 kind, noalias, no materialization hazard) exists to
            // justify guard-FREE static claims, and its hazard bit trips on
            // the very construction calls (`new Array(n).fill(0)`) that build
            // these buffers. The dense guard re-validates the ACTUAL array —
            // shape, raw-f64 packedness, integrity, the hole-free window — at
            // every loop entry, so those static facts are not load-bearing
            // here; a wrong hint is one failed guard -> slow loop. Classic
            // (side-exiting, hole-tolerant) written arrays keep the full set.
            // #10718 store side: the two remaining tests below are DECLARED
            // STATIC TYPE / static fact-graph tests standing in front of a
            // tier whose every correctness obligation is discharged at
            // runtime. `written_untyped_binding_is_guardable` admits the
            // ordinary untyped-JavaScript array binding alongside them — see
            // that function for why the guard, not the hint, is what holds.
            let untyped_guardable = written_untyped_binding_is_guardable(ctx, arr_id);
            if !local_allows_packed_f64_loop_store(ctx, arr_id) && !untyped_guardable {
                return range_loop_reject("store_local_not_allowed");
            }
            if !dense
                && !ctx
                    .native_facts
                    .packed_f64_eligible_for_guarded_store(arr_id)
                && !untyped_guardable
            {
                return range_loop_reject("store_not_fact_eligible");
            }
        } else if !local_is_number_array(ctx, arr_id)
            && !local_is_guardable_untyped_array(ctx, arr_id)
        {
            // #6750: read-only accesses also admit bindings with no
            // usable static ELEMENT type — an `any` parameter (the bcryptjs
            // S-box shape) and the ordinary untyped-JavaScript
            // `const a = new Array(n)` / `const a = []` binding, whose element
            // type erases to `any`. The entry guards/probes re-validate the
            // ACTUAL runtime value — plain-array shape, descriptors, prototype
            // pollution, frozen/sealed, the whole index window, and raw-f64
            // (hole-tolerant) packedness — so a wrong hint costs one failed
            // guard → slow loop, never correctness. Known non-array and
            // known-non-numeric static types stay excluded so ordinary
            // object/string index loops don't grow dead guard chains.
            return range_loop_reject("array_static_type_excluded");
        }
    }
    // The copy's whole question, for the body it is lowered from and the arrays
    // its guard tests.
    let copied = fast_body.as_deref().unwrap_or(body);
    let Some(numbers) = clone_body_is_proven(ctx, copied, counter_id, &accesses) else {
        return range_loop_reject("operand_not_proven");
    };
    let proven_without_number_tests = range_body_is_proven_with(
        ctx,
        copied,
        counter_id,
        &accesses.keys().copied().collect(),
        &std::collections::BTreeSet::from([counter_id]),
    );
    Some(PackedF64RangeLoop {
        numbers,
        proven_without_number_tests,
        counter_id,
        start,
        bound,
        arrays: accesses.into_values().collect(),
        dense,
        fast_body,
    })
}
