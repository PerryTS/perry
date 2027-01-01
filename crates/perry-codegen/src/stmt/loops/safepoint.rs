//! Back-edge GC safepoints and the loop-body shadow-slot reset.

use super::*;
use crate::types::{DOUBLE, I32, I64};

/// Whether to emit loop back-edge safepoint polls — **default ON** (#7682),
/// kill switch `PERRY_GC_MOVING_LOOP_POLLS=0`/`off`/`false`.
///
/// [`emit_gc_loop_safepoint`] consults `loop_purity::loop_may_allocate` and emits nothing
/// for a body that cannot allocate, so numeric and vectorizable loops stay call-free (a
/// `js_gc_loop_safepoint()` CALL at every back-edge would defeat LLVM auto-vectorization
/// and violate the native-region "no runtime calls in hot loop" proofs). A loop that
/// cannot allocate also cannot arm a GC trigger, so that is not a coverage hole.
///
/// Must match the runtime `gc_moving_loop_polls_enabled` (same env, same
/// predicate): a mismatch either defers collections that never drain, or emits
/// `policy::moving_loop_polls_enabled_from_env` carries the full argument for the default.
fn moving_safepoint_polls_enabled() -> bool {
    // Due work is served at the allocations themselves: no poll.
    if crate::codegen::helpers::any_allocation_collects() {
        return false;
    }
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        moving_safepoint_polls_enabled_from_env(
            std::env::var("PERRY_GC_MOVING_LOOP_POLLS").ok().as_deref(),
        )
    })
}

/// Pure env→emit decision, factored out so the default is testable without
/// touching process env or the cached `OnceLock`.
///
/// **Byte-for-byte the same predicate as the runtime's
/// `policy::moving_loop_polls_enabled_from_env`.** They are two crates and
/// cannot share a symbol, so `polls_default_matches_codegen_mirror` in
/// perry-runtime pins the pair against a copy of this table instead. Keep the
/// two in step: a codegen default of OFF against a runtime default of ON is not
/// a lost optimisation, it is a collector that defers nursery pressure to a
/// safepoint that is never emitted (see #7690's regression).
fn moving_safepoint_polls_enabled_from_env(value: Option<&str>) -> bool {
    !matches!(value, Some("0") | Some("off") | Some("false"))
}

/// Emit a `js_gc_loop_safepoint()` after an allocating loop segment has
/// completed and only where the block is not terminated. Body calls must run
/// after `clear_loop_body_shadow_slots`; control calls run after their result
/// has been reduced or discarded. At either point every live heap value is a
/// named local on the shadow stack (no unspilled register temps) — a precise
/// root safepoint where a deferred copying minor can MOVE survivors.
///
/// COVERAGE (Phase 2, follow-up): currently wired into the generic `while`,
/// `do..while`, and `for` back-edges. The specialized/versioned `for`-loop
/// lowering paths in `stmt::loops` (i32-bound-optimized, packed-f64/i32/u32,
/// bulk-fill) and `for-of`/`for-in` do NOT yet emit it, so a hot allocating
/// loop that takes one of those paths won't drain a deferred moving minor until
/// the next event-loop safepoint. Adding the poll to every back-edge across
/// those paths is the remaining Phase 2 codegen work.
pub(crate) fn emit_gc_loop_safepoint(
    ctx: &mut FnCtx<'_>,
    body: &[Stmt],
    controls: &[&perry_hir::Expr],
) -> bool {
    emit_gc_loop_poll_if_needed(ctx, body, controls)
}

/// R-POLL-AT-CALL: the one poll of an iteration, at its back edge after the
/// condition, body and update have all run. A fired poll branches to
/// `reenter`, the block in front of the loop's condition that the loop's entry
/// also passes, so the poll and the values it relocates sit outside the
/// innermost loop and enter it only as loop-entry values.
pub(crate) fn emit_gc_loop_latch_safepoint(
    ctx: &mut FnCtx<'_>,
    body: &[Stmt],
    controls: &[&perry_hir::Expr],
    reenter: &str,
) {
    if !controls.is_empty() {
        bounded_poll::witness(ctx);
    }
    ctx.poll_reenter = Some(reenter.to_string());
    emit_gc_loop_poll_if_needed(ctx, body, controls);
    ctx.poll_reenter = None;
}

/// [`emit_gc_loop_safepoint`]. True when the segment needs a poll.
fn emit_gc_loop_poll_if_needed(
    ctx: &mut FnCtx<'_>,
    body: &[Stmt],
    controls: &[&perry_hir::Expr],
) -> bool {
    crate::verify_facts::life_measure::iteration(ctx, body);
    if crate::codegen::helpers::any_allocation_collects() {
        // No poll here, but `nopoll_clone` asks on every target whether a
        // call-free clone tier took the loop.
        note_call_free_tier(ctx);
        return false;
    }
    if !moving_safepoint_polls_enabled() || ctx.block().is_terminated() {
        return false;
    }
    // Check mode: the end of a body counts against the loop's trip proof.
    if controls.is_empty() {
        bounded_poll::witness(ctx);
    }
    // #7480 step 4: never inside a call-free-by-construction fast clone.
    //
    // `lower_element_shape_versioned_for`
    // and the stable-packed loop tier hoist a guard into a preheader and clone
    // the body against it. All rest on the SAME safety argument: the clone makes no call, therefore
    // allocates nothing, therefore cannot collect, therefore the pointer the
    // preheader cached cannot move. Each verifies that by scanning its own
    // emitted blocks afterwards, and a clone whose call-freeness is unproven is
    // never entered — the deref block branches unconditionally to the slow
    // clone and the fast blocks are left as unreachable code.
    //
    // A back-edge poll is a call. Emitting one into the clone therefore does
    // not make the clone slower; it deletes the clone, silently, with the fast
    // blocks still present in the IR for any census to find. #7690 turning
    // these polls back on by default did exactly that to the ELEMENT-SHAPE
    // clone: `churn_read.ts` went 0.03 s -> 0.54 s on the same compiler, every
    // `perry-codegen` test stayed green, and the only symptom was a benchmark
    // that did not move. That is the failure mode
    // `stmt/element_shape_loop.rs`'s module docs predicted in as many words,
    // and `assert_fast_clone_is_entered` is the assertion that now catches it.
    //
    // Skipping the poll here is not a new licence — it is the rule the line
    // below already applies. A poll exists so that an ALLOCATING loop can defer
    // a collection to a safe point; a body that cannot allocate does not need
    // one, which is precisely why `loop_may_allocate` gates the poll at all.
    // `loop_may_allocate` answers from the HIR body, before specialization, so
    // it cannot see that the clone's `arr[j].f` lowers to a bare load rather
    // than to the generic diamond. Inside a fact scope, it can: the clone is
    // call-free or it is not entered, and the slow clone — lowered after the
    // scope is popped — keeps its poll either way.
    if note_call_free_tier(ctx) {
        return false;
    }
    // Only an ALLOCATING loop body can defer a collection to this poll; skip the
    // poll for pure (non-allocating) bodies so numeric/vectorizable loops stay
    // call-free (a poll defeats LLVM auto-vectorization — measured ~2x on a tight
    // scalar reduction). See `loop_may_allocate` for the safe-direction rationale.
    //
    // The coercing operators (`i < n`, `sum + 1`, `i++`) are alloc-free only
    // over operands `expr_is_inert_primitive` proves are non-pointer
    // primitives — a user-defined `valueOf` is arbitrary JS. The borrow of
    // `ctx` ends with the block so the poll emission below can take it
    // mutably.
    let needs_poll = {
        let guarded_byte_index =
            super::number_local_loop::has_guarded_byte_index(ctx, body, controls);
        let is_inert = |e: &perry_hir::Expr| crate::quiet::inert_operation(ctx, e);
        let body = if region_loop::body_cannot_collect(ctx, body) {
            &[][..]
        } else {
            body
        };
        guarded_byte_index || crate::loop_purity::loop_may_allocate(body, controls, &is_inert)
    };
    if !needs_poll {
        return false;
    }
    emit_armed_gc_loop_safepoint(ctx);
    true
}

/// Is the current block a back edge inside a call-free clone? One of a clone
/// tier (not of `nopoll_clone`'s own copy) counts as a loop that tier took
/// (`ctx.call_free_tier_loops`).
fn note_call_free_tier(ctx: &mut FnCtx<'_>) -> bool {
    if ctx.block().is_terminated() || !in_call_free_clone(ctx) {
        return false;
    }
    if ctx.nopoll_clone_depth == 0 {
        ctx.call_free_tier_loops += 1;
    }
    true
}

/// R-LOOP-NOPOLL-STRIDE: the back edges a `while` loop's call-free copy
/// runs between two looks at the runtime's arming word.
pub(crate) const NOPOLL_STRIDE: u32 = 65_536;

/// The test of a `while` loop's call-free copy (`nopoll_clone::lower_while`),
/// whose condition lowered to `cond`: count down the copy's stride slot and
/// branch to `body` only while both `cond` holds and the count is not
/// spent, one `and` the loop's own branch tests. A spent count is the cold
/// arm: there the condition decides whether the loop ends; when it does not,
/// the slot is reloaded and, when a collection is pending
/// (`PERRY_GC_POLL_ARMED`, the poll's own test), the copy leaves for the
/// generic copy, whose polls drain it. The generic copy starts at the same
/// condition, which only reads: the iteration runs once, there. The current
/// block is recorded as a counting block (`nopoll_clone` proves every cycle
/// of the copy passes one); the copy still holds no call. False (nothing
/// emitted) outside such a copy.
pub(crate) fn emit_stride_test(ctx: &mut FnCtx<'_>, cond: &str, body: &str, exit: &str) -> bool {
    let Some((slot, generic, _)) = ctx.nopoll_stride.clone() else {
        return false;
    };
    let spent_idx = ctx.new_cold_block("nopoll.stride.spent");
    let check_idx = ctx.new_cold_block("nopoll.stride.check");
    let (spent_l, check_l) = (ctx.block_label(spent_idx), ctx.block_label(check_idx));
    let counting = ctx.current_block;
    {
        let blk = ctx.block();
        let n = blk.load(I32, &slot);
        let n1 = blk.sub(I32, &n, "1");
        blk.store(I32, &n1, &slot);
        let more = blk.icmp_ne(I32, &n1, "0");
        let go = blk.and(crate::types::I1, cond, &more);
        blk.cond_br(&go, body, &spent_l);
    }
    if let Some((_, _, ticks)) = ctx.nopoll_stride.as_mut() {
        ticks.push(counting);
    }
    ctx.current_block = spent_idx;
    ctx.block().cond_br(cond, &check_l, exit);
    ctx.current_block = check_idx;
    {
        let blk = ctx.block();
        blk.store(I32, &NOPOLL_STRIDE.to_string(), &slot);
        let armed = blk.load_volatile(I32, "@PERRY_GC_POLL_ARMED");
        let pending = blk.icmp_ne(I32, &armed, "0");
        blk.cond_br(&pending, &generic, body);
    }
    true
}

/// The poll itself: a load of the runtime's arming word, and the call only on
/// the branch where it is non-zero.
///
/// A bare `call void @js_gc_loop_safepoint()` at every allocating back-edge is
/// what #7721 shipped, and it is the most-executed instruction sequence in an
/// allocating loop — 20 million times in `bench/churn_alloc.ts`, 200 million in
/// `churn_alloc_big.ts`. Its no-work path was an out-of-line call into two
/// `OnceLock` acquire loads, an unconditional atomic increment and a
/// thread-local read; on Darwin the last of those is itself a call to
/// `_tlv_get_addr`, Mach-O having no local-exec TLS model. Measured on the
/// quiet bench host that is ~3 ns of pure overhead per back-edge and it moved
/// three all-numeric benchmarks 15–30 %: `churn_alloc` 0.36 s -> 0.42,
/// `push_cls` 0.34 -> 0.40, `push_num` 0.13 -> 0.17.
///
/// `@PERRY_GC_POLL_ARMED == 0` is a PROOF from the runtime that the call would
/// return without doing anything (`perry-runtime/src/gc/poll_arm.rs`), so the
/// guard is not a heuristic and does not change when a collection happens: the
/// word is armed by the same transition that sets `GC_SAFEPOINT_PENDING`, and
/// under `PERRY_GC_SCHEDULE_SEED` it is armed for the life of the process so the
/// seeded schedule still sees every poll it is entitled to select.
///
/// The load is **volatile** for one reason: this word is written by the runtime
/// from calls LLVM cannot see through, and a poll whose load got hoisted out of
/// its loop or CSE'd across an allocating call would read a stale zero and
/// silently stop draining — the #7721 failure mode (a collector with no nursery
/// evacuation) returning as a codegen bug instead of a default. One `ldr` either
/// way; nothing is bought by leaving it to alias analysis.
///
/// The CALL survives in the IR, which is what `gc_call_effects` classifies,
/// what `scripts/gc/gc_root_dominance_check.py` keys its MOVING classification on,
/// and what `tests/loop_safepoint_purity.rs` counts. It has moved into its own
/// block, and that is a real CFG change, not a cosmetic one — the checker's
/// windows are path-based, so a collection point on one arm of a diamond is
/// still a collection point on every path through it.
fn emit_armed_gc_loop_safepoint(ctx: &mut FnCtx<'_>) {
    // A loop may take this poll back when it is closed (bounded_poll::end).
    let revocable = bounded_poll::poll_block(ctx);
    let done_idx = emit_armed_poll_here(ctx);
    if let Some(check) = revocable {
        bounded_poll::poll_emitted(ctx, check, done_idx);
    }
}

/// The loop-entry poll of rule (A) (`bounded_poll::begin`): the armed test and
/// the poll, from the current block. Returns `(check, done)`.
pub(crate) fn emit_entry_poll(ctx: &mut FnCtx<'_>) -> Option<(usize, usize)> {
    if !moving_safepoint_polls_enabled() || ctx.block().is_terminated() || in_call_free_clone(ctx) {
        return None;
    }
    let check = ctx.new_block("gcpoll.entry");
    let label = ctx.block_label(check);
    ctx.block().br(&label);
    ctx.current_block = check;
    let done = emit_armed_poll_here(ctx);
    Some((check, done))
}

/// The armed test and the poll from the current block; the code continues in
/// the returned block.
fn emit_armed_poll_here(ctx: &mut FnCtx<'_>) -> usize {
    let poll_idx = ctx.new_cold_block("gcpoll");
    let done_idx = ctx.new_block("gcpoll.done");
    let poll_label = ctx.block_label(poll_idx);
    let done_label = ctx.block_label(done_idx);
    // Packed fast clones stride the poll: the VOLATILE armed load
    // serializes, and its clobber potential forces the receiver-cache base
    // math to be re-derived on EVERY element (disassembly: the `ldr w, [x]`
    // + `cbz` pair plus a re-mask/re-add per element were the last fat in
    // an otherwise branchless fcsel loop). Gate it on `(i & 63) == 0` —
    // plain scalar ops LLVM folds through its unroller — so the volatile
    // load runs once per 64 iterations. Sound: the clone body is call-free,
    // the poll is its only collection point, and a 64-iteration drain delay
    // on a sub-nanosecond body is far inside the poll contract's tolerance
    // (the arm/drain handshake has no fixed-latency requirement, only
    // eventual progress — see gc/poll_arm.rs).
    if let Some(counter_slot) = ctx.poll_stride_counter_slot.clone() {
        let check_idx = ctx.new_block("gcpoll.stride_check");
        let check_label = ctx.block_label(check_idx);
        {
            let blk = ctx.block();
            let i = blk.load(I32, &counter_slot);
            let masked = blk.and(I32, &i, "63");
            let due_slot = blk.icmp_eq(I32, &masked, "0");
            blk.cond_br(&due_slot, &check_label, &done_label);
        }
        ctx.current_block = check_idx;
    }
    {
        let blk = ctx.block();
        let armed = blk.load_volatile(I32, "@PERRY_GC_POLL_ARMED");
        let due = blk.icmp_ne(I32, &armed, "0");
        blk.cond_br(&due, &poll_label, &done_label);
    }
    ctx.current_block = poll_idx;
    {
        let refresh = ctx
            .receiver_descriptors
            .poll_refreshes()
            .expect("every active receiver descriptor must admit a back-edge poll");
        let blk = ctx.block();
        blk.call_void("js_gc_loop_safepoint", &[]);
        // A fired poll may have MOVED every cached packed receiver — reload
        // each active cache (all scopes: an inner loop's poll must refresh
        // outer clones' caches too) from its GC-updated root before any
        // cached-base access runs again.
        for recipe in &refresh {
            let fresh = blk.load(DOUBLE, &recipe.source_root);
            blk.store(DOUBLE, &fresh, &recipe.rooted_box_slot);
        }
        for recipe in &refresh {
            let fresh = blk.load(DOUBLE, &recipe.rooted_box_slot);
            let bits = blk.bitcast_double_to_i64(&fresh);
            let handle = blk.and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
            blk.store(I64, &handle, &recipe.base_handle_slot);
        }
    }
    // PR-D: the held element bases, from `this`'s GC-updated root.
    crate::expr::index_get::field_base::emit_poll_refresh(ctx)
        .expect("a held field base re-derives at the poll");
    // Cached element bases of validated windows, from their refreshed handles.
    let element_refresh: Vec<(String, String)> = ctx
        .receiver_descriptors
        .masked_window_array_facts()
        .filter_map(|fact| {
            let slot = fact.elements_slot.clone()?;
            let handle = ctx
                .receiver_descriptors
                .base_handle_slot(fact.array_local_id)?
                .to_owned();
            Some((handle, slot))
        })
        .collect();
    {
        let blk = ctx.block();
        for (handle_slot, elements_slot) in &element_refresh {
            let handle = blk.load(I64, handle_slot);
            let elements = blk.array_elements_addr(&handle);
            blk.store(I64, &elements, elements_slot);
        }
    }
    // Loop regions' array bases (S3), from the same GC-updated roots.

    match ctx.poll_reenter.take() {
        Some(reenter) => ctx.block().br(&reenter),
        None => ctx.block().br(&done_label),
    }
    ctx.current_block = done_idx;
    done_idx
}

pub(crate) fn clear_loop_body_shadow_slots(ctx: &mut FnCtx<'_>, body: &[Stmt]) {
    if ctx.block().is_terminated() || ctx.shadow_slot_map.is_empty() {
        return;
    }
    let slots =
        crate::collectors::collect_declared_shadow_slots_in_stmts(body, &ctx.shadow_slot_map);
    if slots.is_empty() {
        return;
    }
    emit_shadow_slot_clears(ctx, &slots);
}

/// The structural rule (R-LOOP-NOPOLL-CLONE): no loop poll is emitted while a
/// loop copy whose EMITTED blocks are verified call-free is being lowered. A
/// call-free copy cannot allocate, so it cannot arm a collection; the poll
/// would be its only call and would discard (or, as a volatile load, pin) it.
/// Every member verifies its own blocks after lowering and is never entered
/// (or is cut back to its generic copy) where a call remains:
///
/// - the fast copy of any admitted `for` / for-of (`nopoll_clone.rs`: every
///   call block is cut to the generic copy);
/// - the element-shape and stable-packed clones (`element_shape_loop.rs`,
///   `stable_packed_loop.rs`);
/// - the packed-f64 clone and the versioned indexed-reader clone with its
///   callback deopt (`versioned_indexed_loop.rs`).
///
/// #9379: the packed-f64 loop clone is the next body the poll comment in
/// `emit_gc_loop_poll_if_needed`
/// predicted — "the next body shape admitted to the matcher that is not
/// provably inert would delete that clone the same way", except this one
/// IS provably inert and was simply not listed. Its entry guard proves a
/// live packed raw-f64 plain Array with the window in bounds, its reads
/// and writes lower to bare `double` load/store on existing slots (so no
/// growth, no realloc, no barrier), and its matcher admits no calls,
/// closures or awaits into the body. `loop_may_allocate` cannot see any
/// of that: it answers from the HIR, where `arr[i] = e` is a generic
/// `IndexSet` that CAN reallocate, which is why it demanded a poll here.
///
/// The poll was not merely costing its own instructions. Its volatile
/// load is a clobber inside the loop, so the cached receiver base had to
/// be re-derived per element — which is why striding it 1-in-64 (#9316)
/// did not recover the loss and removing it does. Measured on
/// `bench_numeric_array_numeric`: 45 -> 38 ms against node's 38.
///
/// A masked-window copy (the range tier's dense and typed-array copies, the
/// straight-line region copies) joins only while its emitted blocks are still
/// to be checked (`leaf_checked_copy_depth`): the check, not the fact, decides,
/// and it runs on the copy without the poll. The copy's side exits and the
/// ordinary loop are lowered outside it and keep their polls.
fn in_call_free_clone(ctx: &FnCtx<'_>) -> bool {
    ctx.nopoll_clone_depth > 0
        || ctx.leaf_checked_copy_depth > 0
            && ctx
                .receiver_descriptors
                .masked_window_array_facts()
                .next()
                .is_some()
        || !ctx.element_shape_loop_facts.is_empty()
        || !ctx.stable_packed_loop_facts.is_empty()
        || ctx.receiver_descriptors.has_packed_f64_loop_facts()
        || ctx.versioned_indexed_loop_facts.last().is_some_and(|fact| {
            matches!(
                fact.guard_mode,
                crate::expr::VersionedIndexedGuardMode::CallbackDeopt { .. }
            )
        })
}

#[cfg(test)]
mod moving_safepoint_poll_default {
    use super::moving_safepoint_polls_enabled_from_env as emit;

    /// Pins codegen's half of the pair. The runtime half is
    /// `gc::tests::triggers::polls_default_is_on`, and
    /// `polls_default_matches_codegen_mirror` pins that the two tables agree.
    ///
    /// Emitting no poll is not "one fewer instruction": it removes the only
    /// precise safepoint a compute-only loop ever reaches, so a nursery
    /// collection the runtime deferred has nowhere to drain.
    #[test]
    fn unset_emits_the_poll() {
        assert!(emit(None), "unset must emit the loop safepoint poll");
        for kill in ["0", "off", "false"] {
            assert!(!emit(Some(kill)), "{kill} must remain the kill switch");
        }
        for on in ["1", "on", "true"] {
            assert!(emit(Some(on)), "{on} must stay an explicit opt-in");
        }
        assert!(
            emit(Some("yes")),
            "only the documented kill-switch spellings may suppress the poll"
        );
    }
}
