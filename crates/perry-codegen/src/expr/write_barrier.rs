//! GC write-barrier emission helpers + stream-subclass `super(...)`
//! lowering (extracted from `expr.rs`, issue #1098). Pure move — no
//! logic changes.

use anyhow::Result;
use perry_hir::Expr;

use super::FnCtx;
use crate::block::LlBlock;
use crate::nanbox::double_literal;
use crate::native_value::LoweredValue;
use crate::types::{DOUBLE, I1, I16, I32, I64, I8};

#[cfg(test)]
#[path = "generic_overhead_tests.rs"]
mod generic_overhead_tests;

#[cfg(test)]
#[path = "static_store_barrier_tests.rs"]
mod static_store_barrier_tests;

/// Gen-GC Phase C2 helper: emit a write barrier after heap-store sites
/// by default. Only explicit `PERRY_WRITE_BARRIERS=0`/`off`/`false`
/// disables emission. Sites with a precise field/element address use
/// `js_write_barrier_slot`; opaque helper stores keep using the
/// compatibility wrapper, which conservatively marks the parent span.
/// The env gate is read once and OnceLock-cached at codegen time.
pub(crate) fn emit_write_barrier(ctx: &mut FnCtx<'_>, parent_bits: &str, child_bits: &str) {
    // A post-store call has no SATB half (the old word is gone; the helper
    // that stored logged it), so a static child leaves it nothing to do.
    if static_child() {
        return;
    }
    // Expression lowering can complete abruptly (for example, an unsupported
    // dynamic `new Worker(path)` lowers to a throwing call + `unreachable`)
    // before an enclosing captured-local assignment reaches its post-store
    // barrier.  `LlBlock` deliberately drops instructions appended after a
    // terminator, but creating the barrier diamond here would still publish
    // two new blocks and put `ctx.current_block` on the second one.  The first
    // then contains uses of the parent/child registers whose definitions were
    // dropped with the terminated assignment block, leaving invalid orphan IR.
    // A terminated path performed no store and cannot reach a barrier, so it
    // is both correct and necessary to leave the CFG untouched.
    if !crate::codegen::write_barriers_enabled() || ctx.block().is_terminated() {
        return;
    }
    let child_bits_value = LoweredValue::js_value_bits(child_bits.to_string());
    ctx.record_lowered_value(
        "WriteBarrier",
        None,
        "write_barrier.child_bits",
        &child_bits_value,
        None,
        None,
        None,
        false,
        false,
        Vec::new(),
    );
    // Same gate #7511 put on the class-field slot store, applied to the
    // opaque-store wrapper. `write_barrier_slot_inner`'s FIRST action is
    // `barrier_child_prologue(child)?` — a non-pointer child returns before it
    // touches the incremental-mark latch, the parent decode or the remembered
    // set — so for every numeric store this call does nothing but cost a call.
    //
    // Runtime array setters now own a precise destination-slot barrier and do
    // not use this opaque compatibility wrapper. Other opaque property-store
    // helpers still reach it when their internal destination is unavailable to
    // generated code.
    //
    // `emit_may_carry_heap_pointer_check` is a deliberate SUPERSET of the
    // runtime predicate (its doc records why the direction is load-bearing,
    // and `gc::tests::inline_pointer_bearing_contract` enumerates the whole
    // 16-bit tag space against it), so this can only skip calls that would
    // have returned immediately.
    let maybe_idx = ctx.new_block("wb.maybe");
    let done_idx = ctx.new_block("wb.done");
    let maybe_l = ctx.block_label(maybe_idx);
    let done_l = ctx.block_label(done_idx);
    let may_carry = emit_may_carry_heap_pointer_check(ctx.block(), child_bits);
    ctx.block().cond_br(&may_carry, &maybe_l, &done_l);
    ctx.current_block = maybe_idx;
    ctx.block()
        .call_void("js_write_barrier", &[(I64, parent_bits), (I64, child_bits)]);
    ctx.block().br(&done_l);
    ctx.current_block = done_idx;
}

thread_local! {
    /// The store being lowered writes a value that is no GC-heap object
    /// (`with_static_child`). It says nothing about the word the store
    /// drops: a pre-store barrier still logs that one (SATB).
    static STATIC_CHILD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn static_child() -> bool {
    STATIC_CHILD.with(std::cell::Cell::get)
}

/// A value whose every result is a String literal (an image literal in the
/// binary's data, never a GC-heap object) or a non-pointer literal, and
/// whose lowering here performs no store: a literal, a selection of
/// literals under a store-free test, or a call of a module function that
/// returns only such selections (`opposite(c)`) with store-free arguments.
fn static_value(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        Expr::String(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined => true,
        Expr::Conditional {
            condition,
            then_expr,
            else_expr,
            ..
        } => store_free(condition) && static_value(ctx, then_expr) && static_value(ctx, else_expr),
        Expr::Call { callee, args, .. } | Expr::RegionCall { callee, args, .. } => {
            let Expr::FuncRef(id) = callee.as_ref() else {
                return false;
            };
            args.iter().all(store_free) && function_returns_static(ctx, *id)
        }
        _ => false,
    }
}

/// Module function `id` completes only with `return <literal selection>`
/// (or by falling off its end: `undefined`).
fn function_returns_static(ctx: &FnCtx<'_>, id: u32) -> bool {
    use perry_hir::Stmt;
    let Some(f) = ctx.numeric_order_functions.iter().find(|f| f.id == id) else {
        return false;
    };
    if f.is_async || f.is_generator || f.was_plain_async {
        return false;
    }
    fn literal(e: &Expr) -> bool {
        match e {
            Expr::String(_)
            | Expr::Number(_)
            | Expr::Integer(_)
            | Expr::Bool(_)
            | Expr::Null
            | Expr::Undefined => true,
            Expr::Conditional {
                then_expr,
                else_expr,
                ..
            } => literal(then_expr) && literal(else_expr),
            _ => false,
        }
    }
    fn returns_ok(stmts: &[Stmt]) -> bool {
        stmts.iter().all(|s| match s {
            Stmt::Return(Some(e), _) => literal(e),
            Stmt::Return(None, _) => true,
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => returns_ok(then_branch) && else_branch.as_deref().is_none_or(returns_ok),
            Stmt::Expr(_) | Stmt::Let { .. } | Stmt::Throw(_) => true,
            _ => false,
        })
    }
    returns_ok(&f.body)
}

/// An expression whose lowering performs no store: no assignment, update,
/// store or call anywhere in it.
fn store_free(e: &Expr) -> bool {
    let bad = matches!(
        e,
        Expr::LocalSet(..)
            | Expr::Update { .. }
            | Expr::PropertySet { .. }
            | Expr::IndexSet { .. }
            | Expr::Call { .. }
            | Expr::RegionCall { .. }
            | Expr::New { .. }
            | Expr::Closure { .. }
    );
    if bad {
        return false;
    }
    let mut ok = true;
    perry_hir::walker::walk_expr_children(e, &mut |c| {
        if ok && !store_free(c) {
            ok = false;
        }
    });
    ok
}

/// Lower the store `receiver.k = value` with `f`; when the receiver is a
/// local or `this` and `value` is `static_value`, its write barrier loses
/// its generational half (it remembers old-to-young edges, and a
/// binary-image String is neither young nor in the heap) and its value
/// test. The SATB half stays: the slot's dropped word is logged while a
/// cycle marks, whatever the new word is (`StoredValue::NonPointer`), unless
/// the slot is proven never to hold a heap pointer. Layout notes and the
/// store itself are unchanged. `PERRY_STATIC_STORE_BARRIERS=1` keeps every
/// barrier whole.
pub(crate) fn with_static_child<R>(
    ctx: &mut FnCtx<'_>,
    receiver: &Expr,
    value: &Expr,
    f: impl FnOnce(&mut FnCtx<'_>) -> R,
) -> R {
    static KEEP: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    let keep = *KEEP.get_or_init(|| {
        matches!(
            std::env::var("PERRY_STATIC_STORE_BARRIERS").as_deref(),
            Ok("1") | Ok("on") | Ok("true")
        )
    });
    let on =
        !keep && matches!(receiver, Expr::This | Expr::LocalGet(_)) && static_value(ctx, value);
    if !on {
        return f(ctx);
    }
    let saved = STATIC_CHILD.with(|c| c.replace(true));
    let out = f(ctx);
    STATIC_CHILD.with(|c| c.set(saved));
    out
}

pub(crate) fn emit_write_barrier_slot_on_block(
    blk: &mut LlBlock,
    parent_bits: &str,
    slot_addr: &str,
    child_bits: &str,
) {
    // A pre-store call: it logs the dropped word first, so a static child
    // (no heap child) does not remove it.
    if !crate::codegen::write_barriers_enabled() {
        return;
    }
    blk.call_void(
        "js_write_barrier_slot",
        &[(I64, parent_bits), (I64, slot_addr), (I64, child_bits)],
    );
}

/// #7511 — `GC_FLAG_TENURED | GC_FLAG_ARENA`, the two header bits that decide
/// whether a parent's slot store can possibly need remembering, and
/// `GC_FLAG_ARENA`, the one answer (an untenured arena object) that cannot.
///
/// Pinned against the runtime constants and the runtime's own predicate
/// (`gc::parent_flags_may_need_remembering`) by `perry-runtime`'s
/// `gc::tests::inline_generation_gate_contract`; codegen cannot `use` the
/// runtime crate, so the values are duplicated and the test is what keeps the
/// two from drifting.
const GC_FLAG_TENURED_OR_ARENA_I8: &str = "34"; // 0x20 | 0x02
const GC_FLAG_ARENA_I8: &str = "2"; // 0x02

/// #7511 — emit the `i1` predicate "this store may need remembered-set work",
/// as a **superset** of the condition the runtime barrier itself acts on.
///
/// ## What the barrier actually does on these workloads
///
/// On `push_cls` / `churn_alloc` / `churn` the array push is the only surviving
/// barrier call site, and `PERRY_GC_TRACE` counts 19,945,222 calls of which
/// 19,743,573 (99.0%) end in `parent_not_old_skips` — with
/// `old_to_young_slow_hits == 0` and `new_inserts == 0`. The remembered set is
/// **never inserted into, not once**, yet the call is made 20 million times and
/// costs ~30% of leaf profile. #7536's value-side test cannot reach any of it:
/// `non_pointer_child_skips == 0`, because the pushed value genuinely *is* a
/// heap pointer. The waste is entirely parent-side.
///
/// ## The clause
///
/// The call is skipped when the header test is false.
///
/// 1. **`gc_flags & (GC_FLAG_TENURED | GC_FLAG_ARENA) != GC_FLAG_ARENA`** — the
///    remembered set keeps valid every word a minor can neither reclaim nor is
///    sure to trace. Those parents are the physically old-gen ones
///    (`barrier_parent_needs_remembering`'s `classify_heap_generation == Old`),
///    the logically tenured ones (`GC_FLAG_TENURED`, whose doc records that a
///    tenured object may stay physically in the nursery while "the trace
///    pretends they're old-gen" — `gc/trace.rs:747`), and the malloc objects
///    (`GC_FLAG_ARENA` clear), which a minor traces only if it reaches them and
///    frees only when its malloc sweep is due. An untenured arena parent is
///    **reclaimed or fully traced by every minor GC**, so the edge is
///    rediscovered and needs no record. The mask and compare cost what the
///    single-bit test did: one `and`, one `icmp`.
///
///    Soundness rests on `Old ⟹ TENURED`, i.e. `!TENURED ⟹ !Old`, so this
///    predicate can only skip a subset of what the runtime already skips — the
///    same superset discipline `emit_may_carry_heap_pointer_check` uses. Every
///    path that places an object into an old-gen block sets the bit in the same
///    breath, and nothing ever clears it:
///      * `gc/copying.rs:612–637` — one `promote` expression selects
///        `arena_alloc_gc_old` AND `GC_FLAG_TENURED`.
///      * `gc/oldgen.rs:1740`, `gc/oldgen.rs:1838` — evacuation / old-page
///        defrag both OR the bit onto the destination header.
///      * `buffer/header.rs:486`, `typedarray/mod.rs:722` — direct old-gen
///        allocations set it immediately after allocating.
///      * `json_tape.rs` allocates through `arena_alloc_gc_old_born_tenured`.
///    The three sites that write the bit all OR it in; none masks it out.
///
/// 2. **No cycle clause** (GCCONC slice 3, R-YOUNG-ROOT). While a cycle marks,
///    a store into an untenured arena parent owes no SATB log: the snapshot
///    pause covered the young space's contents
///    (`perry-runtime gc::barrier::shade_young_root_region`), and a value
///    stored into a young parent later was born after the snapshot or read
///    from the snapshot graph, whose cuts the old parents log. No insertion
///    shading exists any more, so the call would do nothing for such a parent.
///
/// ## Why a live test and not a static claim
///
/// #7501: even a static layout *declaration* is revoked at runtime. Generation
/// is strictly worse — an object's generation changes underneath any static
/// proof the moment a collection promotes it, and `keep` in `chunk()` crosses
/// hundreds of collections between its allocation and its last push. There is
/// no by-construction proof that a parent is young, which is precisely why this
/// reads the live header at the store instead.
///
/// `parent_handle` must be a **validated, non-forwarded GC user pointer** —
/// the caller is responsible for having tested that, because this dereferences
/// `parent_handle - 7`.
pub(crate) fn emit_parent_may_need_remembering_check(
    blk: &mut LlBlock,
    parent_handle: &str,
) -> String {
    let gc_flags_addr = blk.sub(I64, parent_handle, "7");
    let gc_flags_ptr = blk.inttoptr(I64, &gc_flags_addr);
    let gc_flags = blk.load(I8, &gc_flags_ptr);
    let gate_bits = blk.and(I8, &gc_flags, GC_FLAG_TENURED_OR_ARENA_I8);
    blk.icmp_ne(I8, &gate_bits, GC_FLAG_ARENA_I8)
}

/// GCCONC slice 3: "is some cycle marking?" — a plain load of the runtime's
/// `PERRY_GC_SATB_MARKING` byte and a compare. A non-pointer store owes the
/// barrier only then: it may drop a pointer the snapshot must keep. A plain
/// load is enough: a cycle opens and closes only at a collection point, which
/// is a call the load cannot be moved across.
pub(crate) fn emit_satb_marking_check(blk: &mut LlBlock) -> String {
    let flag = blk.load(I8, "@PERRY_GC_SATB_MARKING");
    blk.icmp_ne(I8, &flag, "0")
}

/// #7511 — `js_write_barrier_slot` behind
/// [`emit_parent_may_need_remembering_check`].
///
/// Terminates the current block. On return `ctx.current_block` is the
/// continuation, which every path reaches, so the caller goes on emitting
/// exactly as before.
///
/// Emits nothing at all when barrier emission is compile-time disabled, so
/// `PERRY_WRITE_BARRIERS=0` does not leave a predicate and two blocks wrapped
/// around an empty arm — that knob exists to A/B the barrier's cost, and dead
/// IR in one arm makes the comparison lie (the same reasoning
/// `emit_jsvalue_slot_store_pointer_tested` records).
pub(crate) fn emit_write_barrier_slot_generation_tested(
    ctx: &mut FnCtx<'_>,
    parent_handle: &str,
    parent_bits: &str,
    slot_addr: &str,
    child_bits: &str,
    stem: &str,
) {
    // The push's slot is above the length (`SlotStore::Init`): no dropped
    // word to log, so a static child leaves nothing.
    if static_child() {
        return;
    }
    if !crate::codegen::write_barriers_enabled() {
        return;
    }
    let barrier_idx = ctx.new_block(&format!("{}.barrier", stem));
    let done_idx = ctx.new_block(&format!("{}.barrier.done", stem));
    let barrier_label = ctx.block_label(barrier_idx);
    let done_label = ctx.block_label(done_idx);
    {
        let blk = ctx.block();
        let needed = emit_parent_may_need_remembering_check(blk, parent_handle);
        blk.cond_br(&needed, &barrier_label, &done_label);
    }
    ctx.current_block = barrier_idx;
    {
        let blk = ctx.block();
        // The gate above just dereferenced `parent_handle`'s header, so the
        // runtime need not re-validate or re-classify it: the validated-parent
        // entry takes the raw handle and goes straight to the decoded barrier.
        // `parent_bits` is deliberately unused on this arm — it is the same
        // object, boxed or raw, and the raw handle is what the gate proved.
        // The only caller is the array push: the parent is a GC_TYPE_ARRAY and
        // the slot an inline element below capacity, so the array entry's
        // insert asks only the child's generation.
        let _ = parent_bits;
        blk.call_void(
            "js_write_barrier_slot_array_element",
            &[(I64, parent_handle), (I64, slot_addr), (I64, child_bits)],
        );
        blk.br(&done_label);
    }
    ctx.current_block = done_idx;
}

/// #7715 (B3) — an array ELEMENT store's `js_write_barrier_slot` behind BOTH
/// halves of the question the barrier itself asks, nested value-test-first.
///
/// [`emit_write_barrier_slot_generation_tested`] asks only the parent's half.
/// That is the right shape for the array PUSH (#7511), where the pushed value
/// is a heap pointer 100% of the time and the parent is the only variable. It
/// is the wrong shape for an element OVERWRITE: measured on
/// `gc-handoff/apps/pipeline.ts`, whose `Registry.set` runs `this.vals[i] = v`
/// 1.44 M times, `PERRY_GC_TRACE` counts **1,265,933 barrier calls of which
/// 1,265,925 (99.999%) exit at `non_pointer_child_skips`** — the value is a
/// number, and the call is made anyway because the emitter has no value test
/// at all. `parent_not_old_skips` is **zero** there: the container's backing
/// array is long-lived, so the parent gate alone would skip nothing.
///
/// So the tests are NESTED rather than fused, value first:
///
/// * [`emit_may_carry_heap_pointer_check`] is pure register arithmetic on the
///   stored bits — no memory operand at all. A numeric store pays that and a
///   perfectly-predicted branch.
/// * [`emit_parent_may_need_remembering_check`] loads the parent's header byte
///   AND does a `monotonic` load of the incremental-cycle count. `monotonic`
///   is not hoistable out of a loop, so putting it on the numeric path would
///   charge a non-hoistable load per iteration to the very stores this exists
///   to make free.
///
/// A single fused `and` of the two would do exactly that, which is why this is
/// two branches and not one.
///
/// ## Why skipping on the value test alone is sound
///
/// `write_barrier_slot_inner`'s first action is `barrier_child_prologue(child)`,
/// which returns `None` — before the incremental-mark shading, before the armed
/// check, before the parent decode and before the remembered set — when
/// `decode_heap_addr(child) == 0`. `emit_may_carry_heap_pointer_check` is a
/// documented **superset** of that decode (its doc records why the direction is
/// load-bearing, and `gc::tests::inline_pointer_bearing_contract` enumerates
/// the whole 16-bit tag space against it), so a store this predicate rejects is
/// one the call would have returned from immediately. In particular the SATB /
/// insertion shading is NOT skipped by this half: a value that carries no heap
/// pointer has nothing to shade, which is why the incremental clause lives in
/// the parent test and not here.
///
/// The parent half's obligations are unchanged and are pinned by
/// `gc::tests::inline_generation_gate_contract`.
///
/// `parent_handle` must be a validated, non-forwarded GC user pointer — see
/// [`emit_parent_may_need_remembering_check`].
///
/// ## GCCONC slice 3: `SlotStore::Overwrite` puts the barrier BEFORE the store
///
/// The runtime entry logs the word the slot holds (SATB), so an overwrite's
/// caller emits this first and its slot store after, in the continuation
/// every path reaches. A number can drop a pointer too, so the value test's
/// false edge goes to the numeric arm ([`emit_satb_numeric_arm`]): the
/// marking byte, then the same parent gate, into the same barrier block.
/// `SlotStore::Init` (a fresh object's field, a slot above the array's length)
/// drops nothing the snapshot holds: no numeric arm, and the caller may store
/// first.
pub(crate) fn emit_write_barrier_slot_value_and_generation_tested(
    ctx: &mut FnCtx<'_>,
    parent_handle: &str,
    parent_bits: &str,
    slot_addr: &str,
    child_bits: &str,
    stem: &str,
    store: SlotStore,
) {
    if !crate::codegen::write_barriers_enabled() {
        return;
    }
    if static_child() {
        // No heap child: only the dropped word's SATB log, which an init
        // does not owe.
        if store == SlotStore::Overwrite {
            emit_satb_numeric_overwrite_barrier(ctx, parent_handle, slot_addr, child_bits, stem);
        }
        return;
    }
    let generation_idx = ctx.new_block(&format!("{}.barrier.maybe", stem));
    let barrier_idx = ctx.new_block(&format!("{}.barrier", stem));
    let done_idx = ctx.new_block(&format!("{}.barrier.done", stem));
    let numeric_idx =
        (store == SlotStore::Overwrite).then(|| ctx.new_block(&format!("{stem}.satb_numeric")));
    let generation_label = ctx.block_label(generation_idx);
    let barrier_label = ctx.block_label(barrier_idx);
    let done_label = ctx.block_label(done_idx);
    let not_pointer_label = numeric_idx.map_or(done_label.clone(), |idx| ctx.block_label(idx));
    {
        let blk = ctx.block();
        let may_carry = emit_may_carry_heap_pointer_check(blk, child_bits);
        blk.cond_br(&may_carry, &generation_label, &not_pointer_label);
    }
    ctx.current_block = generation_idx;
    {
        let blk = ctx.block();
        let needed = emit_parent_may_need_remembering_check(blk, parent_handle);
        blk.cond_br(&needed, &barrier_label, &done_label);
    }
    if let Some(numeric_idx) = numeric_idx {
        emit_satb_numeric_arm(
            ctx,
            numeric_idx,
            parent_handle,
            &barrier_label,
            &done_label,
            stem,
        );
    }
    ctx.current_block = barrier_idx;
    {
        let blk = ctx.block();
        // The gate above just dereferenced `parent_handle`'s header, so the
        // runtime need not re-validate or re-classify it: the validated-parent
        // entry takes the raw handle and goes straight to the decoded barrier.
        // `parent_bits` is deliberately unused on this arm — it is the same
        // object, boxed or raw, and the raw handle is what the gate proved.
        let _ = parent_bits;
        blk.call_void(
            "js_write_barrier_slot_validated_parent",
            &[(I64, parent_handle), (I64, slot_addr), (I64, child_bits)],
        );
        blk.br(&done_label);
    }
    ctx.current_block = done_idx;
}

/// What the slot held before the store, for the SATB log (GCCONC slice 3).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum SlotStore {
    /// The slot holds a live value the store drops: the barrier runs first.
    Overwrite,
    /// The slot holds nothing the snapshot reaches (a fresh object's field, a
    /// slot at or above the array's length).
    Init,
}

/// GCCONC slice 3: the numeric arm of a pre-store barrier, emitted into
/// `numeric_idx`. A store whose value carries no heap pointer owes the
/// barrier only while a cycle marks (it may drop a pointer the snapshot
/// holds): `@PERRY_GC_SATB_MARKING != 0` into `<stem>.satb_numeric.gate`,
/// which asks the parent's generation question and enters the same barrier
/// block. While no cycle marks this is the owner-approved +2 instructions.
fn emit_satb_numeric_arm(
    ctx: &mut FnCtx<'_>,
    numeric_idx: usize,
    parent_handle: &str,
    barrier_label: &str,
    done_label: &str,
    stem: &str,
) {
    ctx.current_block = numeric_idx;
    let gate_idx = ctx.new_block(&format!("{stem}.satb_numeric.gate"));
    let gate_label = ctx.block_label(gate_idx);
    {
        let blk = ctx.block();
        let marking = emit_satb_marking_check(blk);
        blk.cond_br(&marking, &gate_label, done_label);
    }
    ctx.current_block = gate_idx;
    let blk = ctx.block();
    let needed = emit_parent_may_need_remembering_check(blk, parent_handle);
    blk.cond_br(&needed, barrier_label, done_label);
}

/// GCCONC slice 3: the pre-store barrier of an overwrite whose VALUE carries
/// no heap pointer by construction (a number, `null`, a static String
/// literal into a slot not proven pointer-free): only the numeric arm, the
/// SATB log of the dropped word. Labels `<stem>.satb_numeric`,
/// `<stem>.barrier`, `<stem>.barrier.done`; on return `ctx.current_block` is
/// the continuation, where the caller stores. `parent_handle` must be a
/// validated, non-forwarded GC user pointer
/// ([`emit_parent_may_need_remembering_check`]).
pub(crate) fn emit_satb_numeric_overwrite_barrier(
    ctx: &mut FnCtx<'_>,
    parent_handle: &str,
    slot_addr: &str,
    child_bits: &str,
    stem: &str,
) {
    if !crate::codegen::write_barriers_enabled() {
        return;
    }
    let numeric_idx = ctx.new_block(&format!("{stem}.satb_numeric"));
    let barrier_idx = ctx.new_block(&format!("{stem}.barrier"));
    let done_idx = ctx.new_block(&format!("{stem}.barrier.done"));
    let numeric_label = ctx.block_label(numeric_idx);
    let barrier_label = ctx.block_label(barrier_idx);
    let done_label = ctx.block_label(done_idx);
    ctx.block().br(&numeric_label);
    emit_satb_numeric_arm(
        ctx,
        numeric_idx,
        parent_handle,
        &barrier_label,
        &done_label,
        stem,
    );
    ctx.current_block = barrier_idx;
    {
        let blk = ctx.block();
        blk.call_void(
            "js_write_barrier_slot_validated_parent",
            &[(I64, parent_handle), (I64, slot_addr), (I64, child_bits)],
        );
        blk.br(&done_label);
    }
    ctx.current_block = done_idx;
}

/// The barriers of a fresh birth's `count` field stores, all made before
/// this with no collection point between them: one parent gate
/// ([`emit_parent_may_need_remembering_check`]) for the whole birth and, only
/// when it fires, one runtime replay (`js_write_barrier_birth_slots`) over the
/// slots, skipping the raw numeric lanes named by bit `i` of `raw`.
///
/// Per-slot [`emit_write_barrier_slot_value_and_generation_tested`] asks the
/// same parent question once per slot; the parent is the same object and
/// nothing between the stores can change its generation or start a cycle (no
/// call, no safepoint), so asking once decides for every slot. The runtime
/// replay does each slot's shading and remembering exactly as the per-slot
/// entry would have, after the last store instead of after each.
///
/// `parent_handle` must be a validated, non-forwarded GC user pointer and
/// `fields` the address of its slot 0.
pub(crate) fn emit_write_barrier_birth_slots_generation_tested(
    ctx: &mut FnCtx<'_>,
    parent_handle: &str,
    fields: &str,
    count: usize,
    raw: u32,
    stem: &str,
) {
    if !crate::codegen::write_barriers_enabled() || count == 0 {
        return;
    }
    let barrier_idx = ctx.new_block(&format!("{}.barrier", stem));
    let done_idx = ctx.new_block(&format!("{}.barrier.done", stem));
    let barrier_label = ctx.block_label(barrier_idx);
    let done_label = ctx.block_label(done_idx);
    {
        let blk = ctx.block();
        let needed = emit_parent_may_need_remembering_check(blk, parent_handle);
        blk.cond_br(&needed, &barrier_label, &done_label);
    }
    ctx.current_block = barrier_idx;
    {
        let blk = ctx.block();
        blk.call_void(
            "js_write_barrier_birth_slots",
            &[
                (I64, parent_handle),
                (I64, fields),
                (I32, &count.to_string()),
                (I32, &raw.to_string()),
            ],
        );
        blk.br(&done_label);
    }
    ctx.current_block = done_idx;
}

/// Store an expression result into a compiler-managed registered root.
/// FinalRootRemark rescans the slot regardless of the expression's type or
/// representation; see `emit_gated_root_nanbox_store` for that proof.
pub(crate) fn emit_root_nanbox_store_for_expr(
    ctx: &mut FnCtx<'_>,
    value: &str,
    root_slot: &str,
    _expr: &Expr,
) {
    emit_gated_root_nanbox_store(ctx, value, root_slot);
}

/// Store into a compiler-managed registered root.
///
/// No insertion barrier is needed here. Budgeted collections rescan every
/// mutable root in `FinalRootRemark`; synchronous collections have no mutator
/// window between root scan and sweep. After that remark, a value generated
/// code can hold is already marked, was born black, came through a barriered
/// heap store, or came through the weak-read barrier. Root dominance forbids
/// an unrooted register from being the value's only home across a collection
/// point. Runtime-owned caches do not share that proof and keep their runtime
/// root barriers.
pub(crate) fn emit_gated_root_nanbox_store(ctx: &mut FnCtx<'_>, value: &str, root_slot: &str) {
    // GC_STORE_AUDIT(ROOT): module-global slot registered as a mutable GC root.
    ctx.block().store(DOUBLE, value, root_slot);
}

pub(crate) fn emit_root_nanbox_store_on_block(blk: &mut LlBlock, value: &str, root_slot: &str) {
    // GC_STORE_AUDIT(ROOT): module-global slot registered as a mutable GC root.
    // See `emit_gated_root_nanbox_store` for the final-remark proof.
    blk.store(DOUBLE, value, root_slot);
}

/// GC layout-note emission (refs #1090) — at heap-slot stores whose
/// content is known statically, record the per-slot value type so the
/// generational GC can decide whether the slot can be pointer-free
/// (skipped during minor scan). Unlike `emit_write_barrier_slot_on_block`
/// this fires unconditionally — the runtime fn is a no-op when slot
/// tracking is off.
pub(crate) fn emit_layout_note_slot_on_block(
    blk: &mut LlBlock,
    parent_bits: &str,
    slot_index: &str,
    value_bits: &str,
) {
    blk.call_void(
        "js_gc_note_slot_layout",
        &[(I64, parent_bits), (I32, slot_index), (I64, value_bits)],
    );
}

/// Value-aware layout note: passes the slot's previous value (`old_bits`) so
/// the runtime can skip the thread-local layout hashmap when the store does not
/// change the slot's pointer-ness (scalar-over-scalar or pointer-over-pointer).
/// Array element-shape bookkeeping still runs for the latter. See
/// `js_gc_note_slot_layout_aware`.
pub(crate) fn emit_layout_note_slot_aware_on_block(
    blk: &mut LlBlock,
    parent_bits: &str,
    slot_index: &str,
    value_bits: &str,
    old_bits: &str,
) {
    blk.call_void(
        "js_gc_note_slot_layout_aware",
        &[
            (I64, parent_bits),
            (I32, slot_index),
            (I64, value_bits),
            (I64, old_bits),
        ],
    );
}

/// Scalar-aware slot store whose GC bookkeeping is gated INLINE on the runtime
/// note's own early return.
///
/// `gc::layout::layout_note_slot_aware` opens with
/// `if !value_is_pointer && !old_is_pointer { return; }` — two tag tests on
/// values the caller already holds. Emitting the call regardless means a
/// `boolean[]` store loop pays a call per element to be told there is nothing
/// to note: 23.5% of such a loop, against 16% for the loop itself (#9237).
///
/// The test is `new || old`, never `new` alone: overwriting a pointer with a
/// boolean IS a pointer→scalar transition the runtime must see, which is why
/// `emit_jsvalue_slot_store_pointer_tested` (new-value only, for class fields
/// under a conforming layout) is not usable here.
///
/// The write barrier rides inside the same arm: it is a no-op unless the NEW
/// value is pointer-bearing, so an arm entered whenever EITHER is
/// pointer-bearing is a superset of what it needs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_scalar_aware_store_gated_on_pointerness(
    ctx: &mut FnCtx<'_>,
    slot_ptr: &str,
    value_double: &str,
    layout_parent_bits: &str,
    slot_index: &str,
    layout_note_needed: bool,
    barrier_parent_bits: &str,
    slot_addr: &str,
    write_barrier_needed: bool,
    stem: &str,
) -> String {
    let (old_bits, value_bits) = {
        let blk = ctx.block();
        let old_double = blk.load(DOUBLE, slot_ptr);
        let old_bits = blk.bitcast_double_to_i64(&old_double);
        // GC_STORE_AUDIT(BARRIERED): the slot write is unconditional; the
        // bookkeeping below is what the pointer test gates.
        blk.store(DOUBLE, value_double, slot_ptr);
        let value_bits = blk.bitcast_double_to_i64(value_double);
        (old_bits, value_bits)
    };
    let write_barrier_emitted = write_barrier_needed && crate::codegen::write_barriers_enabled();
    // The layout note is bookkeeping in its own right: an array literal is
    // born `GC_LAYOUT_POINTER_FREE`, and the note is the only thing that takes
    // it out of that state when a pointer is stored. The caller that emits the
    // barrier itself (`index.rs`'s in-bounds arm) passes no barrier here, so
    // returning early on "no barrier" dropped the note: the
    // collector then skipped the slot and `a = [undefined]; a[0] = f` read a
    // stale pointer after the next scavenge.
    if !layout_note_needed && !write_barrier_emitted {
        return value_bits;
    }
    let book_idx = ctx.new_block(&format!("{stem}.gc_bookkeeping"));
    let done_idx = ctx.new_block(&format!("{stem}.gc_bookkeeping.done"));
    let book_label = ctx.block_label(book_idx);
    let done_label = ctx.block_label(done_idx);
    {
        let blk = ctx.block();
        let new_ptr = emit_may_carry_heap_pointer_check(blk, &value_bits);
        let old_ptr = emit_may_carry_heap_pointer_check(blk, &old_bits);
        let either = blk.or(I1, &new_ptr, &old_ptr);
        blk.cond_br(&either, &book_label, &done_label);
    }
    ctx.current_block = book_idx;
    {
        let blk = ctx.block();
        if layout_note_needed {
            emit_layout_note_slot_aware_on_block(
                blk,
                layout_parent_bits,
                slot_index,
                &value_bits,
                &old_bits,
            );
        }
        if write_barrier_emitted {
            emit_write_barrier_slot_on_block(blk, barrier_parent_bits, slot_addr, &value_bits);
        }
        blk.br(&done_label);
    }
    ctx.current_block = done_idx;
    value_bits
}

/// `_reserved` bits under which `layout_note_slot` may act on a non-pointer
/// value stored at an array's append position: `0x0800`
/// `GC_ARRAY_ELEMENT_SHAPE` (the shape proof must be cleared), `0x2000`
/// `GC_LAYOUT_ALL_POINTERS` (a scalar demotes it to UNKNOWN), and `0x1000`.
/// These are the bits `array_push`'s `ARRAY_PUSH_NUMERIC_CLEAN_I16` proves
/// clear before skipping the same note; its doc carries the per-bit reasoning
/// and why `SIDE_MASK` is absent.
const APPEND_LAYOUT_NOTE_HEADER_BITS_I16: &str = "14336"; // 0x3800

/// The layout note of a dense append (`a[a.length] = v` within capacity),
/// gated inline on the runtime note's own early return. With none of
/// [`APPEND_LAYOUT_NOTE_HEADER_BITS_I16`] set and a value that cannot carry a
/// heap pointer, `layout_note_slot` returns without acting in every layout
/// state, so the call is skipped; otherwise it is made exactly as before.
/// Without the gate a `boolean[]` fill loop paid one call per element to be
/// told there was nothing to note (#13491).
///
/// `arr_handle` must be a live, non-forwarded array head (the caller's guard
/// already read its `_reserved` word), and the caller must bump `length` only
/// after this returns: an append is noted at `slot_index == length`.
pub(crate) fn emit_append_layout_note_gated(
    ctx: &mut FnCtx<'_>,
    arr_handle: &str,
    slot_index: &str,
    value_bits: &str,
    stem: &str,
) {
    let note_idx = ctx.new_block(&format!("{stem}.laynote"));
    let done_idx = ctx.new_block(&format!("{stem}.laynote.done"));
    let note_label = ctx.block_label(note_idx);
    let done_label = ctx.block_label(done_idx);
    {
        let blk = ctx.block();
        let may_carry_pointer = emit_may_carry_heap_pointer_check(blk, value_bits);
        let reserved_addr = blk.sub(I64, arr_handle, "6");
        let reserved_ptr = blk.inttoptr(I64, &reserved_addr);
        let reserved = blk.load(I16, &reserved_ptr);
        let state_bits = blk.and(I16, &reserved, APPEND_LAYOUT_NOTE_HEADER_BITS_I16);
        let header_needs_note = blk.icmp_ne(I16, &state_bits, "0");
        let needs_note = blk.or(I1, &may_carry_pointer, &header_needs_note);
        blk.cond_br(&needs_note, &note_label, &done_label);
    }
    ctx.current_block = note_idx;
    {
        let blk = ctx.block();
        emit_layout_note_slot_on_block(blk, arr_handle, slot_index, value_bits);
        blk.br(&done_label);
    }
    ctx.current_block = done_idx;
}

pub(crate) fn emit_array_numeric_write_note_on_block(
    blk: &mut LlBlock,
    array_bits: &str,
    value_bits: &str,
) {
    blk.call_void(
        "js_array_note_numeric_write",
        &[(I64, array_bits), (I64, value_bits)],
    );
}

pub(crate) fn emit_jsvalue_slot_store_on_block(
    blk: &mut LlBlock,
    slot_ptr: &str,
    value_double: &str,
    layout_parent_bits: &str,
    slot_index: &str,
    layout_note_needed: bool,
    barrier_parent_bits: &str,
    slot_addr: &str,
    write_barrier_needed: bool,
) -> Option<String> {
    emit_jsvalue_slot_store_on_block_inner(
        blk,
        slot_ptr,
        value_double,
        layout_parent_bits,
        slot_index,
        layout_note_needed,
        barrier_parent_bits,
        slot_addr,
        write_barrier_needed,
        false,
        None,
    )
}

/// As [`emit_jsvalue_slot_store_on_block`] with a caller-supplied `value_bits`
/// (the array push, #7469).
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_jsvalue_slot_store_with_value_bits_on_block(
    blk: &mut LlBlock,
    slot_ptr: &str,
    value_double: &str,
    value_bits: &str,
    layout_parent_bits: &str,
    slot_index: &str,
    layout_note_needed: bool,
    barrier_parent_bits: &str,
    slot_addr: &str,
    write_barrier_needed: bool,
) -> Option<String> {
    emit_jsvalue_slot_store_on_block_inner(
        blk,
        slot_ptr,
        value_double,
        layout_parent_bits,
        slot_index,
        layout_note_needed,
        barrier_parent_bits,
        slot_addr,
        write_barrier_needed,
        false,
        Some(value_bits),
    )
}

/// As [`emit_jsvalue_slot_store_on_block`], but for an **in-place element
/// overwrite** of a slot that already holds a valid value: routes the layout
/// note through `js_gc_note_slot_layout_aware`, which loads the previous slot
/// value and skips the thread-local layout hashmap when old and new have the
/// same heap-pointer classification. Array element-shape bookkeeping still
/// runs for pointer-over-pointer. Use only where the slot is guaranteed
/// initialized (array `arr[i] = …` overwrites), not for fresh-slot
/// appends/literals or object field writes (which are POINTER_FREE-dominated
/// and only pay the extra load).
/// This is the dominant per-write cost on downgraded `any[]` numeric loops
/// (#5094) and gives ~9× on `bench_numeric_array_downgrade` without regressing
/// `bench_object_property`.
pub(crate) fn emit_jsvalue_slot_store_scalar_aware_on_block(
    blk: &mut LlBlock,
    slot_ptr: &str,
    value_double: &str,
    layout_parent_bits: &str,
    slot_index: &str,
    layout_note_needed: bool,
    barrier_parent_bits: &str,
    slot_addr: &str,
    write_barrier_needed: bool,
) -> Option<String> {
    emit_jsvalue_slot_store_on_block_inner(
        blk,
        slot_ptr,
        value_double,
        layout_parent_bits,
        slot_index,
        layout_note_needed,
        barrier_parent_bits,
        slot_addr,
        write_barrier_needed,
        true,
        None,
    )
}

/// The scalar-aware slot store with its layout note DEFERRED to the caller:
/// loads the slot's previous value, writes the new one through the shared
/// (audited) store, and returns `(value_bits, old_bits)` so the caller can
/// decide inline whether the runtime note would act at all before calling it.
/// The caller owns the note and the barrier.
pub(crate) fn emit_jsvalue_slot_store_deferred_layout_note_on_block(
    blk: &mut LlBlock,
    slot_ptr: &str,
    value_double: &str,
) -> (String, String) {
    let old_double = blk.load(DOUBLE, slot_ptr);
    let old_bits = blk.bitcast_double_to_i64(&old_double);
    let value_bits = emit_jsvalue_slot_store_on_block_inner(
        blk,
        slot_ptr,
        value_double,
        "",
        "",
        false,
        "",
        "",
        false,
        false,
        None,
    )
    .unwrap_or_else(|| blk.bitcast_double_to_i64(value_double));
    (value_bits, old_bits)
}

/// #7511 — emit the `i1` predicate "these NaN-boxed bits MAY carry a heap
/// pointer", as a superset of every heap address the runtime can decode.
///
/// This is the codegen mirror of `perry-runtime::gc::barrier::decode_heap_addr`
/// and `gc::layout::layout_pointer_bearing_bits`, narrowed to the part that can
/// be decided from the top 16 bits alone. Both runtime functions resolve a heap
/// address in exactly two situations:
///
/// - the NaN-box tag is `POINTER_TAG` / `STRING_TAG` / `BIGINT_TAG`
///   (`0x7FFD` / `0x7FFF` / `0x7FFA`), or
/// - the value is a **bare** heap address: all-zero high 16 bits
///   (`decode_heap_addr`'s `(bits >> 48) != 0` reject,
///   `layout_pointer_bearing_bits`' `bits <= POINTER_MASK` range) and at or
///   above a low floor — `0x10000` in `decode_heap_addr`, `0x1000` in
///   `layout_pointer_bearing_bits`. The **lower** of the two floors is used
///   here, so neither runtime predicate can accept a value this one rejects.
///
/// Everything else — every plain IEEE double, `SHORT_STRING_TAG` (inline data,
/// not a pointer), `JS_HANDLE`, the `0x7FFC` primitives, `INT32_TAG`,
/// `STATIC_DISPATCH_TAG` — is rejected by both, so this predicate is `false`
/// for them. The floor is what keeps `0.0` — whose bit pattern is all zeros,
/// and which is one of the most-stored values in any program — on the fast
/// path instead of colliding with the bare-address arm.
///
/// **The direction of the approximation is load-bearing.** The refinements the
/// runtime applies *after* these tests (a null pointer payload, a misaligned
/// address, an arena page-map miss) are all further REJECTIONS. Dropping them
/// can only make this predicate say "maybe" where the runtime would say "no" —
/// an extra call that does nothing. It can never say "no" where the runtime
/// would say "yes", which is the direction that strands a child.
/// `perry-runtime`'s `gc::tests::inline_pointer_bearing_contract` enumerates
/// the entire 16-bit tag space against both runtime predicates to pin exactly
/// that, and `nanbox::inline_pointer_bearing_top16_set_covers_every_heap_tag`
/// pins the comparand set against the tag constants.
pub(crate) fn emit_may_carry_heap_pointer_check(blk: &mut LlBlock, value_bits: &str) -> String {
    use crate::nanbox::{BIGINT_TAG_TOP16_I64, POINTER_TAG_TOP16_I64, STRING_TAG_TOP16_I64};
    // `layout_pointer_bearing_bits`' floor (`0x1000`), the lower of the two.
    const BARE_HEAP_ADDR_FLOOR_I64: &str = "4096";
    let top16 = blk.lshr(I64, value_bits, "48");
    let top16_zero = blk.icmp_eq(I64, &top16, "0");
    let above_floor = blk.icmp_uge(I64, value_bits, BARE_HEAP_ADDR_FLOOR_I64);
    let is_raw_addr = blk.and(I1, &top16_zero, &above_floor);
    let is_pointer_tag = blk.icmp_eq(I64, &top16, POINTER_TAG_TOP16_I64);
    let is_string_tag = blk.icmp_eq(I64, &top16, STRING_TAG_TOP16_I64);
    let is_bigint_tag = blk.icmp_eq(I64, &top16, BIGINT_TAG_TOP16_I64);
    let tagged = blk.or(I1, &is_pointer_tag, &is_string_tag);
    let tagged = blk.or(I1, &tagged, &is_bigint_tag);
    blk.or(I1, &tagged, &is_raw_addr)
}

/// The EXACT codegen mirror of `perry-runtime::gc::layout::layout_pointer_bearing_bits`
/// (not the superset above): a `POINTER_TAG` / `STRING_TAG` / `BIGINT_TAG`
/// value bears a pointer iff its 48-bit payload is non-zero; every other
/// NaN-boxed tag never does; a bare value bears one iff it lies in
/// `[0x1000, POINTER_MASK]` and is 8-byte aligned. `bits <= POINTER_MASK`
/// already implies an all-zero top word, which is the runtime's
/// `tag >= 0x7FF8…` rejection. Used where a store's GC layout note is skipped
/// only when the runtime itself would return without acting, so the answer
/// must match the runtime on every input.
pub(crate) fn emit_layout_pointer_bearing_check(blk: &mut LlBlock, value_bits: &str) -> String {
    use crate::nanbox::{
        BIGINT_TAG_TOP16_I64, POINTER_MASK_I64, POINTER_TAG_TOP16_I64, STRING_TAG_TOP16_I64,
    };
    let top16 = blk.lshr(I64, value_bits, "48");
    let is_pointer_tag = blk.icmp_eq(I64, &top16, POINTER_TAG_TOP16_I64);
    let is_string_tag = blk.icmp_eq(I64, &top16, STRING_TAG_TOP16_I64);
    let is_bigint_tag = blk.icmp_eq(I64, &top16, BIGINT_TAG_TOP16_I64);
    let tagged = blk.or(I1, &is_pointer_tag, &is_string_tag);
    let tagged = blk.or(I1, &tagged, &is_bigint_tag);
    let payload = blk.and(I64, value_bits, POINTER_MASK_I64);
    let payload_nonzero = blk.icmp_ne(I64, &payload, "0");
    let above_floor = blk.icmp_uge(I64, value_bits, "4096");
    let within_mask = blk.icmp_ule(I64, value_bits, POINTER_MASK_I64);
    let low_bits = blk.and(I64, value_bits, "7");
    let aligned = blk.icmp_eq(I64, &low_bits, "0");
    let bare = blk.and(I1, &above_floor, &within_mask);
    let bare = blk.and(I1, &bare, &aligned);
    blk.select(I1, &tagged, I1, &payload_nonzero, &bare)
}

/// Class-field JSValue slot store. A live pointer test gates the write
/// barrier; object tracing derives its layout from ShapeId.
/// `write_barrier_needed` as in [`emit_jsvalue_slot_store_value_tested`]:
/// false only for a slot proven pointer-free or an init.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_jsvalue_slot_store_pointer_tested(
    ctx: &mut FnCtx<'_>,
    slot_ptr: &str,
    value_double: &str,
    layout_parent_bits: &str,
    barrier_parent_bits: &str,
    slot_addr: &str,
    write_barrier_needed: bool,
    stem: &str,
) -> Option<String> {
    emit_jsvalue_slot_store_pointer_tested_known(
        ctx,
        slot_ptr,
        value_double,
        layout_parent_bits,
        barrier_parent_bits,
        slot_addr,
        write_barrier_needed,
        stem,
        false,
    )
}

/// [`emit_jsvalue_slot_store_pointer_tested`] for a caller that knows whether
/// the stored value is a heap pointer: with `value_is_heap_pointer` (a pool
/// atom literal, always a `STRING_TAG` heap string) the live "may carry a
/// heap pointer" test is omitted, since it would always pass. The parent's
/// remembering check and the barrier itself are unchanged.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_jsvalue_slot_store_pointer_tested_known(
    ctx: &mut FnCtx<'_>,
    slot_ptr: &str,
    value_double: &str,
    layout_parent_bits: &str,
    barrier_parent_bits: &str,
    slot_addr: &str,
    write_barrier_needed: bool,
    stem: &str,
    value_is_heap_pointer: bool,
) -> Option<String> {
    emit_jsvalue_slot_store_value_tested(
        ctx,
        slot_ptr,
        value_double,
        layout_parent_bits,
        barrier_parent_bits,
        slot_addr,
        write_barrier_needed,
        stem,
        if value_is_heap_pointer {
            StoredValue::HeapPointer
        } else {
            StoredValue::Any
        },
    )
}

/// BARRIER1: what a store's lowering knows about the stored word, from the
/// field's kind fact (wpfacts F2: the union, over every write of every unit,
/// of what the slot holds) or from the value expression. It decides only
/// the value test in front of the barrier; the parent gate, the SATB log of
/// the dropped word and the runtime entry are the same for every variant.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum StoredValue {
    /// Anything: the live "may carry a heap pointer" test
    /// ([`emit_may_carry_heap_pointer_check`], 11 instructions).
    Any,
    /// Always a heap object (a field whose kind is object only, a pool atom
    /// literal): no value test, straight to the parent gate.
    HeapPointer,
    /// An object, `true`, `false`, `null` or `undefined` (field kind within
    /// object|boolean|null|undefined). The four primitives (and the hole)
    /// share the top 16 bits `0x7FFC`; every other word takes the pointer
    /// arm, where the runtime decodes the child again, so the test is a
    /// superset of the runtime's own "heap child" decode on every input.
    /// A primitive drops the slot's old word too: it takes the SATB arm.
    ObjectOrPrimitive,
    /// Never a heap child (a number, boolean, `null` or `undefined` by
    /// construction, or a static child: `with_static_child`). No value test
    /// and no generational half; the dropped word is still logged while a
    /// cycle marks: only the SATB arm
    /// ([`emit_satb_numeric_overwrite_barrier`]).
    NonPointer,
}

impl StoredValue {
    /// `Any`, or `NonPointer` for a value with non-pointer bits by
    /// construction.
    pub(crate) fn of_value(non_pointer: bool) -> Self {
        if non_pointer {
            StoredValue::NonPointer
        } else {
            StoredValue::Any
        }
    }
}

/// Top 16 bits of `TAG_UNDEFINED`, `TAG_NULL`, `TAG_FALSE`, `TAG_TRUE` and
/// the hole (`nanbox::TAG_*`): no heap pointer has them.
const PRIMITIVE_TAG_TOP16_I64: &str = "32764"; // 0x7FFC

/// [`emit_jsvalue_slot_store_pointer_tested_known`] with the value test
/// chosen by [`StoredValue`].
///
/// `write_barrier_needed` is false only when the SLOT is proven never to
/// hold a heap pointer (the field's kind fact) or the store is an init that
/// drops nothing the snapshot reaches. A value that is no heap pointer is
/// `StoredValue::NonPointer`, never `false` here: the store still drops the
/// slot's old word, which the SATB arm logs while a cycle marks.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_jsvalue_slot_store_value_tested(
    ctx: &mut FnCtx<'_>,
    slot_ptr: &str,
    value_double: &str,
    layout_parent_bits: &str,
    barrier_parent_bits: &str,
    slot_addr: &str,
    write_barrier_needed: bool,
    stem: &str,
    stored: StoredValue,
) -> Option<String> {
    // `emit_write_barrier_slot_on_block` emits nothing when barrier emission is
    // compile-time disabled, so counting `write_barrier_needed` alone would put
    // a predicate, a `cond_br` and two blocks around an arm holding only a
    // `br` under `PERRY_WRITE_BARRIERS=0`. That knob exists to A/B the barrier's
    // cost; leaving dead IR in one arm of the A/B is exactly the kind of thing
    // that makes such a comparison lie.
    let write_barrier_emitted = write_barrier_needed && crate::codegen::write_barriers_enabled();
    if !write_barrier_emitted {
        // GC_STORE_AUDIT(POINTER_FREE): the slot is proven never to hold a heap
        // pointer, or the store is an init, or barriers are compiled out.
        ctx.block().store(DOUBLE, value_double, slot_ptr);
        return None;
    }
    // A static child (`with_static_child`) is no heap child: no value test
    // and no generational arm, only the SATB log of the dropped word.
    // `PERRY_FACTS_LITERAL_STRINGS=0` keeps the caller's value test.
    let stored = if static_child() && super::literal_strings::enabled() {
        StoredValue::NonPointer
    } else {
        stored
    };
    let value_bits = ctx.block().bitcast_double_to_i64(value_double);
    if stored == StoredValue::NonPointer {
        // `layout_parent_bits` is the receiver's validated, non-forwarded GC
        // user pointer (see the pointer arm below).
        emit_satb_numeric_overwrite_barrier(ctx, layout_parent_bits, slot_addr, &value_bits, stem);
        // GC_STORE_AUDIT(BARRIERED): the SATB arm above ran first; the value is
        // no heap child, so nothing is remembered or shaded.
        ctx.block().store(DOUBLE, value_double, slot_ptr);
        return Some(value_bits);
    }
    let value_is_heap_pointer = stored == StoredValue::HeapPointer;
    let bookkeeping_idx = ctx.new_block(&format!("{stem}.gc_bookkeeping"));
    let done_idx = ctx.new_block(&format!("{stem}.gc_bookkeeping.done"));
    let bookkeeping_label = ctx.block_label(bookkeeping_idx);
    let done_label = ctx.block_label(done_idx);
    // GCCONC slice 3: the barrier runs BEFORE the store, so the slot still holds
    // the word the store drops (the SATB log). A number can drop a pointer too:
    // while a cycle marks, the non-pointer arm also takes the barrier
    // (`emit_satb_marking_check`, +2 instructions while no cycle marks).
    let numeric_idx =
        (!value_is_heap_pointer).then(|| ctx.new_block(&format!("{stem}.satb_numeric")));
    let not_pointer_label = match numeric_idx {
        Some(idx) => ctx.block_label(idx),
        None => done_label.clone(),
    };
    {
        let blk = ctx.block();
        match stored {
            StoredValue::HeapPointer => blk.br(&bookkeeping_label),
            StoredValue::Any => {
                let may_carry_pointer = emit_may_carry_heap_pointer_check(blk, &value_bits);
                blk.cond_br(&may_carry_pointer, &bookkeeping_label, &not_pointer_label);
            }
            StoredValue::ObjectOrPrimitive => {
                let top16 = blk.lshr(I64, &value_bits, "48");
                let not_primitive = blk.icmp_ne(I64, &top16, PRIMITIVE_TAG_TOP16_I64);
                blk.cond_br(&not_primitive, &bookkeeping_label, &not_pointer_label);
            }
            StoredValue::NonPointer => unreachable!("the SATB-only arm returned above"),
        }
    }
    ctx.current_block = bookkeeping_idx;
    {
        // #7871: the parent's half. `layout_parent_bits` is the receiver's
        // validated, non-forwarded GC USER POINTER — the conforming check above
        // dereferences it at `-6`, and `emit_layout_note_slot_on_block` decodes
        // it the same way — so it is exactly what
        // `emit_parent_may_need_remembering_check` documents as its input.
        //
        // The barrier keeps its own block so an IR census can see whether the
        // gate was reached at all: a `cond_br` INTO `<stem>.barrier` is the
        // difference between "guarded" and "silently deleted".
        let barrier_idx = ctx.new_block(&format!("{stem}.barrier"));
        let barrier_label = ctx.block_label(barrier_idx);
        {
            let blk = ctx.block();
            let needed = emit_parent_may_need_remembering_check(blk, layout_parent_bits);
            blk.cond_br(&needed, &barrier_label, &done_label);
        }
        if let Some(numeric_idx) = numeric_idx {
            emit_satb_numeric_arm(
                ctx,
                numeric_idx,
                layout_parent_bits,
                &barrier_label,
                &done_label,
                stem,
            );
        }
        ctx.current_block = barrier_idx;
        {
            let blk = ctx.block();
            emit_write_barrier_slot_on_block(blk, barrier_parent_bits, slot_addr, &value_bits);
            blk.br(&done_label);
        }
    }
    ctx.current_block = done_idx;
    // GC_STORE_AUDIT(BARRIERED): the slot write itself is unconditional; the
    // barrier above ran first unless the stored bits carry no heap pointer and
    // no cycle marks.
    ctx.block().store(DOUBLE, value_double, slot_ptr);
    Some(value_bits)
}

#[allow(clippy::too_many_arguments)]
fn emit_jsvalue_slot_store_on_block_inner(
    blk: &mut LlBlock,
    slot_ptr: &str,
    value_double: &str,
    layout_parent_bits: &str,
    slot_index: &str,
    layout_note_needed: bool,
    barrier_parent_bits: &str,
    slot_addr: &str,
    write_barrier_needed: bool,
    scalar_aware: bool,
    value_bits_override: Option<&str>,
) -> Option<String> {
    // The scalar-aware layout note needs the slot's PREVIOUS value to decide
    // whether the slot's pointer-ness actually changed; load it before the
    // store overwrites it. Only when both a note is needed and the caller opted
    // into the scalar-aware path (the slot is a valid in-place overwrite).
    let old_bits = if scalar_aware && layout_note_needed {
        let old_double = blk.load(DOUBLE, slot_ptr);
        Some(blk.bitcast_double_to_i64(&old_double))
    } else {
        None
    };
    let value_bits = (layout_note_needed || write_barrier_needed).then(|| {
        value_bits_override
            .map(ToOwned::to_owned)
            .unwrap_or_else(|| blk.bitcast_double_to_i64(value_double))
    });
    // GCCONC slice 3: the barrier runs before the store so the runtime entry
    // reads the word the store drops (SATB). It is a GC leaf; its remembered
    // half reads only the slot's address, so the order is otherwise free.
    if write_barrier_needed {
        let bits = value_bits.as_deref().expect("value bits for the barrier");
        emit_write_barrier_slot_on_block(blk, barrier_parent_bits, slot_addr, bits);
    }
    // GC_STORE_AUDIT(BARRIERED): generated heap JSValue stores route through this shared emitter.
    blk.store(DOUBLE, value_double, slot_ptr);
    let Some(value_bits) = value_bits else {
        return None;
    };
    if layout_note_needed {
        match old_bits.as_deref() {
            // Same-classification overwrites leave the GC slot mask unchanged.
            // The aware note skips the general layout pipeline; its runtime
            // pointer-over-pointer arm still maintains Array element-shape
            // metadata (#5094).
            Some(old) => emit_layout_note_slot_aware_on_block(
                blk,
                layout_parent_bits,
                slot_index,
                &value_bits,
                old,
            ),
            None => {
                emit_layout_note_slot_on_block(blk, layout_parent_bits, slot_index, &value_bits)
            }
        }
    }
    Some(value_bits)
}

/// Issue #562 — `super({ ... })` for `class X extends ReadableStream`,
/// `WritableStream`, or `TransformStream`. Extracts the underlying
/// source/sink/transformer callbacks from the inline object literal,
/// lowers each one (TAG_UNDEFINED for missing fields), and calls the
/// runtime `*_subclass_init` shim — which allocates the stream registry
/// handle and stashes it on `this` under `__perry_stream_handle__`.
///
/// `kind` is one of `"readable"` / `"writable"` / `"transform"` —
/// matches the SuperCall arm's `parent_name` switch in expr.rs.
pub(crate) fn lower_stream_super_init(
    ctx: &mut FnCtx<'_>,
    kind: &str,
    super_args: &[Expr],
) -> Result<String> {
    let undef_lit = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));

    // Pre-extract field exprs so we don't hold a borrow across `lower_expr`.
    let opts_props: Option<Vec<(String, Expr)>> = match super_args.first() {
        Some(first) => crate::lower_call::extract_literal_options(ctx, first),
        None => None,
    };
    let qstrat_props: Option<Vec<(String, Expr)>> = match super_args.get(1) {
        Some(second) => crate::lower_call::extract_literal_options(ctx, second),
        None => None,
    };
    if (super_args.first().is_some() && opts_props.is_none())
        || (super_args.get(1).is_some() && qstrat_props.is_none())
    {
        return lower_stream_super_init_runtime(ctx, kind, super_args);
    }

    // Lower the canonical callback set per stream kind. Fields not
    // present (or callable arg shape that isn't an inline literal) fall
    // back to TAG_UNDEFINED — matches the existing `new ReadableStream
    // / WritableStream / TransformStream` lowerings in
    // `lower_call/builtin.rs`.
    // #11789 sweep: every option value, the stream-strategy `highWaterMark`
    // included, is lowered and rooted FIRST, in source order, each across the
    // ones after it (the callbacks are closures, so each is an allocation and
    // `start` is held while `pull` is built). They are read back together
    // below the last one and only then assigned to their callback slot.
    const START: usize = 0;
    const PULL: usize = 1;
    const CANCEL: usize = 2;
    const WRITE: usize = 3;
    const CLOSE: usize = 4;
    const ABORT: usize = 5;
    const TRANSFORM: usize = 6;
    const FLUSH: usize = 7;
    const HWM: usize = 8;
    let mut operands: Vec<&Expr> = Vec::new();
    let mut targets: Vec<Option<usize>> = Vec::new();
    if let Some(props) = &opts_props {
        for (k, vexpr) in props {
            let target = match (kind, k.as_str()) {
                ("readable", "start") => Some(START),
                ("readable", "pull") => Some(PULL),
                ("readable", "cancel") => Some(CANCEL),
                ("writable", "write") => Some(WRITE),
                ("writable", "close") => Some(CLOSE),
                ("writable", "abort") => Some(ABORT),
                ("transform", "start") => Some(START),
                ("transform", "transform") => Some(TRANSFORM),
                ("transform", "flush") => Some(FLUSH),
                // Lowered for side effects (closure-capture collection,
                // string-pool registration, etc.) but the value is discarded.
                _ => None,
            };
            operands.push(vexpr);
            targets.push(target);
        }
    } else if let Some(first) = super_args.first() {
        // Caller passed something that isn't a recognized shape — lower
        // for side effects so closure analysis stays consistent.
        operands.push(first);
        targets.push(None);
    }
    if let Some(qprops) = &qstrat_props {
        for (k, vexpr) in qprops {
            operands.push(vexpr);
            targets.push((k == "highWaterMark").then_some(HWM));
        }
    } else if let Some(second) = super_args.get(1) {
        operands.push(second);
        targets.push(None);
    }
    let (operand_values, stream_group) =
        crate::lower_call::lower_operand_list_rooted(ctx, &operands)?;
    let mut slots: [String; 8] = std::array::from_fn(|_| undef_lit.clone());
    let mut hwm = double_literal(1.0);
    for (target, value) in targets.iter().zip(operand_values) {
        match target {
            Some(HWM) => hwm = value,
            Some(slot) => slots[*slot] = value,
            None => {}
        }
    }
    let [start, pull, cancel, write, close, abort, transform, flush] = slots;

    // `this` (NaN-boxed pointer) — the runtime shim stashes the handle
    // on it via `js_object_set_field_by_name`.
    let this_slot = ctx.this_stack.last().cloned();
    let this_box = match this_slot {
        Some(slot) => ctx.block().load(DOUBLE, &slot),
        None => undef_lit.clone(),
    };

    let runtime_fn = match kind {
        "readable" => "js_readable_stream_subclass_init",
        "writable" => "js_writable_stream_subclass_init",
        "transform" => "js_transform_stream_subclass_init",
        _ => unreachable!("lower_stream_super_init: unexpected kind {}", kind),
    };

    let blk = ctx.block();
    match kind {
        "readable" => {
            blk.call(
                DOUBLE,
                runtime_fn,
                &[
                    (DOUBLE, &this_box),
                    (DOUBLE, &start),
                    (DOUBLE, &pull),
                    (DOUBLE, &cancel),
                    (DOUBLE, &hwm),
                ],
            );
        }
        "writable" => {
            blk.call(
                DOUBLE,
                runtime_fn,
                &[
                    (DOUBLE, &this_box),
                    (DOUBLE, &write),
                    (DOUBLE, &close),
                    (DOUBLE, &abort),
                    (DOUBLE, &hwm),
                ],
            );
        }
        "transform" => {
            blk.call(
                DOUBLE,
                runtime_fn,
                &[
                    (DOUBLE, &this_box),
                    (DOUBLE, &start),
                    (DOUBLE, &transform),
                    (DOUBLE, &flush),
                    (DOUBLE, &hwm),
                ],
            );
        }
        _ => unreachable!(),
    }
    stream_group.release(ctx);

    Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
}

/// `super(source, strategy[, readableStrategy])` of a web stream subclass
/// whose source or strategy is no literal: every argument is evaluated, then
/// the objects are read at run time ([[Get]]) in the order Node's stream
/// constructors read them (keys the runtime shim does not take are read
/// too); an absent `highWaterMark` is 1.
fn lower_stream_super_init_runtime(
    ctx: &mut FnCtx<'_>,
    kind: &str,
    super_args: &[Expr],
) -> Result<String> {
    // (object: 0 source, 1 strategy, 2 readable strategy; key)
    let reads: &[(usize, &str)] = match kind {
        "readable" => &[
            (1, "size"),
            (1, "highWaterMark"),
            (0, "type"),
            (0, "start"),
            (0, "pull"),
            (0, "cancel"),
        ],
        "writable" => &[
            (0, "type"),
            (1, "size"),
            (1, "highWaterMark"),
            (0, "start"),
            (0, "write"),
            (0, "close"),
            (0, "abort"),
        ],
        "transform" => &[
            (0, "readableType"),
            (0, "writableType"),
            (0, "start"),
            (1, "highWaterMark"),
            (1, "size"),
            (2, "highWaterMark"),
            (2, "size"),
            (0, "transform"),
            (0, "flush"),
            (0, "cancel"),
        ],
        _ => unreachable!("lower_stream_super_init_runtime: unexpected kind {kind}"),
    };
    let (runtime_fn, passed): (&str, [(usize, &str); 3]) = match kind {
        "readable" => (
            "js_readable_stream_subclass_init",
            [(0, "start"), (0, "pull"), (0, "cancel")],
        ),
        "writable" => (
            "js_writable_stream_subclass_init",
            [(0, "write"), (0, "close"), (0, "abort")],
        ),
        _ => (
            "js_transform_stream_subclass_init",
            [(0, "start"), (0, "transform"), (0, "flush")],
        ),
    };
    crate::rooting::with_scoped_arguments(ctx, super_args, |ctx, a| {
        let objs: Vec<Expr> = (0..3)
            .map(|i| a.get(i).cloned().unwrap_or(Expr::Undefined))
            .collect();
        crate::lower_call::config_reads_multi(ctx, &objs, reads, |ctx, r| {
            let at = |read: (usize, &str)| {
                let i = reads.iter().position(|x| *x == read).expect("a read");
                r[i].clone()
            };
            let mut vals = Vec::with_capacity(4);
            for read in passed {
                vals.push(crate::expr::lower_expr(ctx, &at(read))?);
            }
            vals.push(crate::lower_call::config_or(
                ctx,
                &at((1, "highWaterMark")),
                "1.0",
            )?);
            let this_box = match ctx.this_stack.last().cloned() {
                Some(slot) => ctx.block().load(DOUBLE, &slot),
                None => double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
            };
            ctx.block().call(
                DOUBLE,
                runtime_fn,
                &[
                    (DOUBLE, &this_box),
                    (DOUBLE, &vals[0]),
                    (DOUBLE, &vals[1]),
                    (DOUBLE, &vals[2]),
                    (DOUBLE, &vals[3]),
                ],
            );
            Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
        })
    })
}

/// Initialize Node's classic stream base class on an existing subclass
/// instance. Unlike `new Readable/Writable(opts)`, `super(opts)` must keep the
/// object identity allocated for the derived class and attach stream state to it.
pub(crate) fn lower_node_stream_super_init(
    ctx: &mut FnCtx<'_>,
    kind: &str,
    super_args: &[Expr],
) -> Result<String> {
    let undef_lit = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    // #11789 sweep: the options are held across the (ignored) trailing
    // arguments' evaluation.
    let (arg_values, args_group) = crate::lower_call::lower_call_args_rooted(ctx, super_args)?;
    let opts = arg_values
        .first()
        .cloned()
        .unwrap_or_else(|| undef_lit.clone());

    let this_box = match ctx.this_stack.last().cloned() {
        Some(slot) => ctx.block().load(DOUBLE, &slot),
        None => undef_lit.clone(),
    };

    let runtime_fn = match kind {
        "readable" => "js_node_stream_readable_subclass_init",
        "writable" => "js_node_stream_writable_subclass_init",
        "duplex" => "js_node_stream_duplex_subclass_init",
        "transform" => "js_node_stream_transform_subclass_init",
        "passthrough" => "js_node_stream_passthrough_subclass_init",
        _ => unreachable!(
            "lower_node_stream_super_init: unexpected Node stream kind {}",
            kind
        ),
    };
    ctx.block()
        .call(DOUBLE, runtime_fn, &[(DOUBLE, &this_box), (DOUBLE, &opts)]);
    args_group.release(ctx);

    Ok(undef_lit)
}

/// `super(n)` for a source-compiled `class X extends Array` (lru-cache's
/// `ZeroArray` etc.): perry models the instance as a plain object, so size it
/// and install the Array surface via the runtime `js_array_subclass_init`
/// (mirrors `lower_node_stream_super_init` / the EventEmitter subclass init).
pub(crate) fn lower_array_super_init(ctx: &mut FnCtx<'_>, super_args: &[Expr]) -> Result<String> {
    let undef_lit = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    let (args, args_group) = crate::lower_call::lower_call_args_rooted(ctx, super_args)?;

    let this_box = match ctx.this_stack.last().cloned() {
        Some(slot) => ctx.block().load(DOUBLE, &slot),
        None => undef_lit.clone(),
    };

    let (args_ptr, args_len) = if args.is_empty() {
        ("null".to_string(), "0".to_string())
    } else {
        let buf = ctx.func.alloca_entry_array(DOUBLE, args.len());
        for (i, value) in args.iter().enumerate() {
            let slot = ctx
                .block()
                .gep(DOUBLE, &buf, &[(crate::types::I64, &i.to_string())]);
            ctx.block().store(DOUBLE, value, &slot);
        }
        let ptr = ctx.block().next_reg();
        ctx.block().emit_raw(format!(
            "{} = getelementptr [{} x double], ptr {}, i64 0, i64 0",
            ptr,
            args.len(),
            buf
        ));
        (ptr, args.len().to_string())
    };
    ctx.block().call(
        DOUBLE,
        "js_array_subclass_init_args",
        &[
            (DOUBLE, &this_box),
            (crate::types::PTR, &args_ptr),
            (crate::types::I64, &args_len),
        ],
    );

    let rooted_result = undef_lit;
    args_group.release(ctx);
    Ok(rooted_result)
}

/// #5137: node's `EventEmitter.init` on `this_box` for a source-compiled
/// `class X extends EventEmitter` (node:events). Shared by the
/// explicit-`super()` arm (`expr/this_super_call.rs`) and the
/// no-own-constructor `new` path (`lower_call/new.rs`). The runtime helper
/// gives `this` its own `_events`/`_eventsCount`/`_maxListeners`; the
/// `.on`/`.emit`/`.once`/… methods are inherited from the shared
/// `EventEmitter.prototype`, as in node. Reached when an EventEmitter
/// subclass's real npm source is compiled — e.g. commander's `Command` under
/// `perry.compilePackages`, where the `new Command()` → `js_commander_*`
/// native-shim path is intentionally off.
/// The own keys node's `EventEmitter.init` adds to a fresh `this`, in order
/// (`perry-runtime` `js_event_emitter_subclass_init`; `_maxListeners` only
/// when the prototype's is falsy). A subclass's family layout leads with
/// them (`layout_families`); a birth that adds anything else gets the
/// object's overflow, so this list decides speed only.
pub(crate) const EVENT_EMITTER_INIT_KEYS: [&str; 3] = ["_events", "_eventsCount", "_maxListeners"];

pub(crate) fn lower_event_emitter_subclass_init(
    ctx: &mut FnCtx<'_>,
    this_box: &str,
    options_box: &str,
) {
    ctx.block().call(
        DOUBLE,
        "js_event_emitter_subclass_init",
        &[(DOUBLE, this_box), (DOUBLE, options_box)],
    );
}

pub(crate) fn lower_event_emitter_async_resource_subclass_init(
    ctx: &mut FnCtx<'_>,
    this_box: &str,
    options_box: &str,
) {
    ctx.block().call(
        DOUBLE,
        "js_event_emitter_async_resource_subclass_init",
        &[(DOUBLE, this_box), (DOUBLE, options_box)],
    );
}
