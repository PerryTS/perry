//! #6750 follow-up: masked-window versioning for STRAIGHT-LINE statement runs.
//!
//! The dense range-loop tiers (`loops.rs`) hoist per-access array-read guards
//! to the loop preheader — but bcryptjs ships `_encipher` fully UNROLLED: 16
//! Feistel rounds of `S[l >>> 24]` / `S[0x100 | ((l >> 16) & 0xff)]` /
//! `P[k]` reads as ~130 consecutive scalar statements with no loop to
//! version. This module applies the same speculation to a maximal run of
//! region-safe statements: probe the accessed arrays once at region entry,
//! branch into a fast copy whose masked reads are bare inline loads (via the
//! shared [`MaskedWindowArrayFact`] machinery), or fall through to the
//! ordinary per-access lowering.
//!
//! A region-safe statement is `Stmt::Expr` of a scalar `LocalSet` / `Update`
//! / pure expression — the same effect-free walk the dense loop matcher uses
//! (`packed_f64_range_loop_pure_expr_collect`): no calls, closures, awaits,
//! stores, or `Stmt::Let` (a Let lowered once per copy would leave post-region
//! reads pointing at only the last copy's alloca). Reads on ineligible
//! receivers (dynamic indices like `lr[off]`, non-array bindings) don't stop
//! the region — they simply lower per-access in every copy. An array binding
//! REASSIGNED inside the region is dropped from the eligible set, so its
//! reads keep full JS semantics.
//!
//! Tier chain (each copy duplicates the region, so only the two tiers that
//! matter are emitted — rarer shapes keep the per-access path):
//!   1. `ta_i32` — every eligible array probes as an Int32Array whose length
//!      covers the merged window (`js_typed_feedback_masked_window_ta_kind`,
//!      O(1)); loads are `load i32` through the hoisted data pointer.
//!   2. `plain_f64` — every eligible array passes the dense plain-array
//!      window guard (O(1) once the RawF64 layout flag is set; the dense-i32
//!      plain tier is deliberately NOT emitted here — its per-entry window
//!      scan is O(window), which a hot small function would pay on every
//!      call).
//!   3. slow — the untouched per-access lowering.
//!
//! Safety mirrors the dense-loop fast copies: the fast copies' statements
//! cannot write memory (no stores/calls admitted), typed-array storage never
//! moves (`BYTE_CELLS_MOVE`) and view backings are thread-lifetime allocations, and plain-array
//! loads re-derive the element base from the binding's slot at every access,
//! so a GC triggered by an allocating scalar op (string concat) cannot leave
//! a stale pointer behind.

use crate::collectors::i32_locals::StrictI32Facts;
use anyhow::Result;
use perry_hir::{Expr, Stmt};

use super::loops::{
    PackedF64RangeArrayAccess, local_is_number_array, local_is_untyped_candidate,
    masked_window_expression_is_non_collecting, packed_f64_range_loop_pure_expr_collect,
    packed_loop_array_binding_storage_is_addressable, record_packed_f64_range_static_access,
};
use super::{emit_shadow_clears_after_stmt, lower_stmt};
use crate::expr::{
    FnCtx, MaskedWindowArrayFact, MaskedWindowElem, TypedFeedbackContract, TypedFeedbackKind,
    emit_typed_feedback_register_site, lower_expr,
};
use crate::types::{DOUBLE, I1, I32, I64};

const _: () = assert!(!crate::runtime_abi::BYTE_CELLS_MOVE);

/// Minimum number of masked static-window reads on eligible arrays a region
/// must contain before the probe call + region duplication pays for itself.
/// `_encipher` has ~130; hand-rolled crypto/codec rounds have ≥ 16.
const REGION_MIN_TRACKED_READS: usize = 8;

/// Counter-id sentinel for the shared pure-expression walk: no HIR local uses
/// `u32::MAX`, so the walk's counter-relative arm never fires and every
/// tracked read must carry a static index window.
const REGION_NO_COUNTER: u32 = u32::MAX;

pub(super) struct MaskedWindowRegionArray {
    pub array_id: u32,
    /// Merged static window over every tracked read of this array.
    pub lo: i64,
    pub hi: i64,
    /// Representation-selection Phase 2: the binding carries a
    /// `storage_inline_proven` I32 `BufferViewSlot` whose CONSTANT length
    /// covers the merged window — the ta_i32 classification is a compile-time
    /// fact, so no runtime probe is needed for this array. When EVERY region
    /// array is proven, the region lowers as a single guard-free fast copy
    /// (no probes, no plain/slow copies, no branches).
    pub proven_ta_i32: bool,
}

/// One scheduled fast-copy type refinement: after lowering the statement at
/// `stmt_offset`, override (or restore) `local_id`'s static type.
pub(super) struct RegionRefinement {
    pub stmt_offset: usize,
    pub local_id: u32,
    /// `true` → set `Type::Number`; `false` → restore the original type (the
    /// local was reassigned a value we can no longer prove numeric).
    pub set_number: bool,
    /// #6794 follow-up (a): when `true`, the ta_i32 fast copy ALSO binds
    /// `local_id` to a region-scoped i32 shadow slot (`i32_counter_slots`) at
    /// this point, so a `>>>`/`&`/`^` chain on an untyped-init local stays in
    /// native i32 instead of paying a branchless ToInt32 tower per op (the
    /// bcryptjs `_encipher` residual: `l/r` init from a dynamic `lr[off]` read,
    /// so they never earn a static i32 slot). Only set on `set_number`
    /// refinements whose local has EVERY in-region write strictly-i32-bounded
    /// (per `is_strictly_i32_bounded_expr`) and is never un-refined — so every
    /// write maintains the slot and the value is always a true signed i32.
    pub as_i32: bool,
}

pub(super) struct MaskedWindowRegion {
    /// Number of consecutive statements the region consumes.
    pub len: usize,
    /// Eligible arrays (static-window reads only, never written in-region,
    /// addressable number-array or untyped bindings).
    pub arrays: Vec<MaskedWindowRegionArray>,
    /// Flow-ordered type refinements applied ONLY inside the fast copies:
    /// an untyped local written a provably-numeric value (a fact-covered
    /// read, or any ToNumber/ToInt32-producing operator) is `Type::Number`
    /// from that statement on, so downstream scalar ops lower numerically
    /// (inline coercion towers) instead of through the `js_dynamic_*`
    /// dispatch calls. The slow copy sees the original types — full dynamic
    /// semantics — and the fast copies compute identical VALUES for numeric
    /// inputs, which the entry guards established.
    pub refinements: Vec<RegionRefinement>,
}

/// True when `stmt` contains at least one `LocalGet`-received read with a
/// static index window — the cheap pre-filter that keeps the quadratic-ish
/// region scan off plain arithmetic runs.
fn stmt_has_masked_read(stmt: &Stmt) -> bool {
    fn expr_has(expr: &Expr) -> bool {
        if let Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } = expr
            && matches!(object.as_ref(), Expr::LocalGet(_))
            && crate::collectors::static_index_window(index).is_some()
        {
            return true;
        }
        let mut found = false;
        perry_hir::walker::walk_expr_children(expr, &mut |child| {
            found = found || expr_has(child);
        });
        found
    }
    matches!(stmt, Stmt::Expr(expr) if expr_has(expr))
}

/// Count masked static-window reads on `eligible` arrays inside `expr`.
fn count_masked_reads(expr: &Expr, eligible: &std::collections::HashSet<u32>) -> usize {
    let mut count = 0;
    if let Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } = expr
        && let Expr::LocalGet(id) = object.as_ref()
        && eligible.contains(id)
        && crate::collectors::static_index_window(index).is_some()
    {
        count += 1;
    }
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        count += count_masked_reads(child, eligible);
    });
    count
}

/// True when `expr` provably evaluates to a JS number in a fast copy, under
/// `refined` (locals already proven number at this program point) and
/// `eligible` (arrays whose static-window reads the entry guard proved
/// numeric).
///
/// BigInt is the trap here: `1n * 1n`, `-1n`, `~1n`, `1n << 1n` are all
/// BigInts, so arithmetic/bitwise operators do NOT unconditionally produce
/// numbers. What IS sound is the mixed-type rule: when at least one operand
/// is a proven number, `-`/`*`/`/`/`%`/`**`/`&`/`|`/`^`/`<<`/`>>` either
/// produce a Number or THROW a TypeError ("cannot mix BigInt") — and a
/// statement that throws never completes, so its scheduled refinement is
/// unobservable. `>>>` and unary `+` throw on ANY BigInt operand, so they
/// are unconditionally number-or-throw; `+` (Add) needs BOTH sides proven
/// (string concatenation); `-x`/`~x` need the operand proven.
fn expr_is_number_under(
    ctx: &FnCtx<'_>,
    refined: &std::collections::HashSet<u32>,
    eligible: &std::collections::HashSet<u32>,
    expr: &Expr,
) -> bool {
    use perry_hir::{BinaryOp, UnaryOp};
    match expr {
        Expr::Number(_) | Expr::Integer(_) | Expr::NumberCoerce(_) => true,
        Expr::LocalGet(id) => {
            refined.contains(id)
                || matches!(
                    ctx.stable_local_type_proof(id),
                    Some(perry_hir::types::Type::Number | perry_hir::types::Type::Int32)
                )
        }
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            matches!(object.as_ref(), Expr::LocalGet(id) if eligible.contains(id))
                && crate::collectors::static_index_window(index).is_some()
        }
        Expr::Binary {
            op, left, right, ..
        } => match op {
            // ToUint32 has no BigInt form — `1n >>> 0n` throws — so the
            // result, when the statement completes, is always a Number.
            BinaryOp::UShr => true,
            // Number-or-throw when one side is a proven number: the BigInt
            // forms of these ops require BOTH operands BigInt (mixing
            // throws), and every non-BigInt primitive coerces to Number.
            BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::Sub
            | BinaryOp::Mul
            | BinaryOp::Div
            | BinaryOp::Mod
            | BinaryOp::Pow => {
                expr_is_number_under(ctx, refined, eligible, left)
                    || expr_is_number_under(ctx, refined, eligible, right)
            }
            BinaryOp::Add => {
                expr_is_number_under(ctx, refined, eligible, left)
                    && expr_is_number_under(ctx, refined, eligible, right)
            }
        },
        Expr::Unary { op, operand } => match op {
            // Unary `+` is ToNumber, which throws on BigInt.
            UnaryOp::Pos => true,
            // `-x` / `~x` on a BigInt yield BigInts — need the operand proven.
            UnaryOp::Neg | UnaryOp::BitNot => expr_is_number_under(ctx, refined, eligible, operand),
            UnaryOp::Not => false,
        },
        Expr::Conditional {
            condition: _,
            then_expr,
            else_expr,
            ..
        } => {
            expr_is_number_under(ctx, refined, eligible, then_expr)
                && expr_is_number_under(ctx, refined, eligible, else_expr)
        }
        Expr::Logical { left, right, .. } => {
            expr_is_number_under(ctx, refined, eligible, left)
                && expr_is_number_under(ctx, refined, eligible, right)
        }
        Expr::MathImul(_, _)
        | Expr::MathPow(_, _)
        | Expr::MathMin(_)
        | Expr::MathMax(_)
        | Expr::MathAbs(_)
        | Expr::MathSqrt(_)
        | Expr::MathFloor(_)
        | Expr::MathCeil(_)
        | Expr::MathRound(_)
        | Expr::MathTrunc(_)
        | Expr::MathSign(_)
        | Expr::MathF16round(_) => true,
        _ => false,
    }
}

/// #6794 follow-up (a): region locals eligible for i32-slot refinement — a
/// `LocalSet` target whose EVERY in-region write is strictly-i32-bounded (a
/// bitwise / `| 0` / `Math.imul` result, i.e. a true signed i32) and that is
/// never an `Update` target (`x++` is full-f64 ToNumeric, not a mod-2^32 wrap).
///
/// Uses EMPTY oracle / const sets: `is_strictly_i32_bounded_expr`'s bitwise and
/// `| 0` arms are self-contained (they don't consult any of those sets), so this
/// soundly admits the Blowfish round shape (`l = (l ^ P[k]) | 0`,
/// `r = ((… S[…] …) ^ …) | 0`) while conservatively dropping copy-shaped writes
/// (`l = r`, which would need the function-wide i32-ranged oracle).
fn region_i32_bounded_write_locals(stmts: &[Stmt]) -> std::collections::HashSet<u32> {
    let empty = std::collections::HashSet::new();
    let empty_views = std::collections::HashMap::new();
    let mut written: std::collections::HashSet<u32> = std::collections::HashSet::new();
    let mut disqualified: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for stmt in stmts {
        match stmt {
            Stmt::Expr(Expr::LocalSet(id, value)) => {
                written.insert(*id);
                let strict = crate::collectors::is_strictly_i32_bounded_expr(
                    value,
                    StrictI32Facts {
                        known_i32_ranged_locals: &empty,
                        flat_const_ids: &empty,
                        flat_row_alias_ids: &empty,
                        clamp_fn_ids: &empty,
                        int_ta_views: &empty_views,
                        // #7700: this region walker deliberately consults none of
                        // the function-wide oracles (see the doc comment), so it
                        // has no numeric-local evidence either — a `u8[k]` write
                        // source keyed on a bare local drops out, exactly like the
                        // copy-shaped writes it already drops.
                        numeric_locals: &empty,
                    },
                    &mut |_| {},
                );
                if !strict {
                    disqualified.insert(*id);
                }
            }
            Stmt::Expr(Expr::Update { id, .. }) => {
                disqualified.insert(*id);
            }
            _ => {}
        }
    }
    written.retain(|id| !disqualified.contains(id));
    written
}

/// Phase 2: decompose a region-admissible proven-view element store —
/// `IndexSet`/`PutValueSet` on a `storage_inline_proven` integer-element view
/// receiver with an exact-i32 index shape. Element writes cannot rebind the
/// receiver, resize it, or move its storage (a proven view's binding is
/// sealed, so nothing can rebind or detach its storage), and the
/// checked-store lowering emits no calls, so the statement is safe inside
/// every region copy.
fn proven_view_store_parts<'e>(
    ctx: &FnCtx<'_>,
    expr: &'e Expr,
) -> Option<(u32, &'e Expr, &'e Expr)> {
    let (object, index, value) = match expr {
        Expr::IndexSet {
            object,
            index,
            value,
            ..
        } => (object, index, value),
        Expr::PutValueSet {
            target,
            key,
            value,
            receiver,
            ..
        } => {
            let (Expr::LocalGet(t), Expr::LocalGet(r)) = (target.as_ref(), receiver.as_ref())
            else {
                return None;
            };
            if t != r {
                return None;
            }
            (target, key, value)
        }
        _ => return None,
    };
    let Expr::LocalGet(id) = object.as_ref() else {
        return None;
    };
    if !crate::expr::local_is_proven_int_store_view(ctx, *id) {
        return None;
    }
    if !crate::expr::index_is_exact_i32_shape(ctx, index) {
        return None;
    }
    Some((*id, index, value))
}

/// Ctx-aware operand collect for admitted proven-view stores: the same pure
/// shapes as `packed_f64_range_loop_pure_expr_collect`, plus two ctx-backed
/// index forms the ctx-free walk cannot see — a compile-time-constant index
/// (`P[BLOWFISH_NUM_ROUNDS + 1]`, resolved through module-const folding) is a
/// tracked single-element window, and an exact-i32 dynamic index on a proven
/// inline view (`lr[off]`) is a pure UNTRACKED read (it lowers per-access
/// through the checked tier in every copy).
fn region_store_operand_collect(
    ctx: &FnCtx<'_>,
    expr: &Expr,
    accesses: &mut std::collections::BTreeMap<u32, PackedF64RangeArrayAccess>,
) -> bool {
    if !masked_window_expression_is_non_collecting(ctx, expr) {
        return false;
    }
    match expr {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            let Expr::LocalGet(arr_id) = object.as_ref() else {
                return false;
            };
            let window = crate::collectors::static_index_window(index).or_else(|| {
                crate::expr::int_range_expr(ctx, index)
                    .filter(|range| range.min == range.max)
                    .map(|range| (range.min, range.max))
            });
            if let Some((lo, hi)) = window {
                if lo < 0 || hi >= i64::from(i32::MAX) {
                    return false;
                }
                if !region_store_operand_collect(ctx, index, accesses) {
                    return false;
                }
                record_packed_f64_range_static_access(accesses, *arr_id, lo, hi);
                return true;
            }
            crate::expr::local_is_proven_int_store_view(ctx, *arr_id)
                && crate::expr::index_is_exact_i32_shape(ctx, index)
                && region_store_operand_collect(ctx, index, accesses)
        }
        Expr::LocalGet(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::Bool(_)
        | Expr::Null
        | Expr::Undefined => true,
        Expr::Binary { left, right, .. } | Expr::Compare { left, right, .. } => {
            region_store_operand_collect(ctx, left, accesses)
                && region_store_operand_collect(ctx, right, accesses)
        }
        Expr::Unary { operand, .. } | Expr::NumberCoerce(operand) => {
            region_store_operand_collect(ctx, operand, accesses)
        }
        _ => false,
    }
}

/// The first statement that the copy's question
/// ([`super::loops::statements_are_proven`]) refuses, with `eligible` and the
/// arrays an enclosing copy's guard has already tested.
fn first_unproven_statement(
    ctx: &FnCtx<'_>,
    stmts: &[Stmt],
    eligible: &std::collections::HashSet<u32>,
) -> Option<usize> {
    let arrays: std::collections::BTreeSet<u32> = eligible
        .iter()
        .copied()
        .chain(
            ctx.receiver_descriptors
                .masked_window_array_facts()
                .map(|fact| fact.array_local_id),
        )
        .collect();
    let scope = super::loops::CloneScope {
        arrays: &arrays,
        counter: None,
        length_of: &[],
        numbers: &Default::default(),
    };
    stmts.iter().position(|stmt| {
        !super::loops::statements_are_proven(ctx, std::slice::from_ref(stmt), &scope)
    })
}

/// Match a masked-window region starting at `stmts[0]`. Returns `None` when
/// the run is too short, tracks no eligible array, or carries fewer than
/// [`REGION_MIN_TRACKED_READS`] tracked reads.
pub(super) fn try_match_masked_window_region(
    ctx: &FnCtx<'_>,
    stmts: &[Stmt],
) -> Option<MaskedWindowRegion> {
    if !stmts.first().is_some_and(stmt_has_masked_read) {
        return None;
    }
    let mut accesses: std::collections::BTreeMap<u32, PackedF64RangeArrayAccess> =
        std::collections::BTreeMap::new();
    let mut written: std::collections::HashSet<u32> = std::collections::HashSet::new();
    // Phase 2: receivers of admitted proven-view element STORES. An element
    // write never rebinds/resizes/moves a proven inline typed array, so such
    // statements are region-safe — but a stored-to array must never be in the
    // masked-READ eligible set (kept read-only).
    let mut store_receivers: std::collections::HashSet<u32> = std::collections::HashSet::new();
    let mut len = 0usize;
    for stmt in stmts {
        let ok = match stmt {
            Stmt::Expr(Expr::LocalSet(id, value)) => {
                let mut trial = accesses.clone();
                if masked_window_expression_is_non_collecting(ctx, value)
                    && packed_f64_range_loop_pure_expr_collect(
                        value,
                        REGION_NO_COUNTER,
                        true,
                        &mut trial,
                        None,
                    )
                {
                    accesses = trial;
                    written.insert(*id);
                    true
                } else {
                    false
                }
            }
            Stmt::Expr(expr @ Expr::Update { id, .. }) => {
                written.insert(*id);
                masked_window_expression_is_non_collecting(ctx, expr)
            }
            Stmt::Expr(expr) => {
                if let Some((receiver_id, index, value)) = proven_view_store_parts(ctx, expr) {
                    // Admit the store: its index/value sub-expressions are held
                    // to the ctx-aware collect rule (their masked reads join
                    // the tracked set — `lr[off] = r ^ P[K + 1]` tracks the
                    // `P[...]` read, resolving `K` through compile-time
                    // constants).
                    let mut trial = accesses.clone();
                    if region_store_operand_collect(ctx, index, &mut trial)
                        && region_store_operand_collect(ctx, value, &mut trial)
                    {
                        accesses = trial;
                        store_receivers.insert(receiver_id);
                        len += 1;
                        continue;
                    }
                    break;
                }
                let mut trial = accesses.clone();
                if masked_window_expression_is_non_collecting(ctx, expr)
                    && packed_f64_range_loop_pure_expr_collect(
                        expr,
                        REGION_NO_COUNTER,
                        true,
                        &mut trial,
                        None,
                    )
                {
                    accesses = trial;
                    true
                } else {
                    false
                }
            }
            _ => false,
        };
        if !ok {
            break;
        }
        len += 1;
    }
    if len == 0 || accesses.is_empty() {
        return None;
    }

    let mut arrays = Vec::new();
    for access in accesses.values() {
        // A binding written anywhere in the region (`S = T` rebinding, or a
        // tracked store) is dropped from the eligible set — its reads keep
        // the ordinary per-access lowering in every copy. Element-STORE
        // receivers (admitted proven-view stores) are likewise kept out: the
        // eligible read set stays read-only.
        if access.written
            || written.contains(&access.array_id)
            || store_receivers.contains(&access.array_id)
        {
            continue;
        }
        if access.counter.is_some() {
            continue;
        }
        let Some((lo, hi)) = access.stat else {
            continue;
        };
        if lo < 0 || hi >= i64::from(i32::MAX) {
            continue;
        }
        if !packed_loop_array_binding_storage_is_addressable(ctx, access.array_id)
            || ctx.scalar_replaced_arrays.contains_key(&access.array_id)
        {
            continue;
        }
        // Already covered by an active fact (this run sits inside a dense
        // range-loop fast copy) — its reads inline through that fact; a
        // second, nested versioning would only add per-iteration probes.
        if ctx
            .receiver_descriptors
            .masked_window_array_facts()
            .any(|fact| fact.array_local_id == access.array_id)
        {
            continue;
        }
        // Phase 2 proven class: an inline-storage-proven Int32 view whose
        // constant length covers the window classifies as ta_i32 at COMPILE
        // time (kind fixed at construction, length immutable, storage
        // non-movable, in-window reads in-bounds by arithmetic). Requires an
        // undowngraded view (`allows_noalias` + `scope_idx`) exactly like the
        // sibling proven tiers — hazard paths (closure capture, unknown-call
        // escape, aliasing) clear those markers when the tracked data slot can
        // no longer be trusted, and this tier emits NO runtime re-validation.
        let proven_ta_i32 = ctx
            .receiver_descriptors
            .buffer_view(access.array_id)
            .is_some_and(|view| {
                view.pointer_state.is_stable()
                    && view.storage_inline_proven
                    && view.native_owned.is_none()
                    && view.alias.allows_noalias()
                    && view.scope_idx.is_some()
                    && view.index_unit == crate::native_value::BufferIndexUnit::Element
                    && matches!(view.elem, crate::native_value::BufferElem::I32)
                    && matches!(
                        view.length_source,
                        Some(crate::native_value::LengthSource::Constant(len)) if hi < len
                    )
            });
        if !proven_ta_i32
            && !local_is_number_array(ctx, access.array_id)
            && !local_is_untyped_candidate(ctx, access.array_id)
        {
            continue;
        }
        arrays.push(MaskedWindowRegionArray {
            array_id: access.array_id,
            lo,
            hi,
            proven_ta_i32,
        });
    }
    if arrays.is_empty() {
        return None;
    }

    if std::env::var("PERRY_REPSEL_DEBUG").as_deref() == Ok("1") {
        eprintln!(
            "masked-region match in {}: len={} arrays={:?} stores={:?}",
            ctx.source_function,
            len,
            arrays
                .iter()
                .map(|a| (a.array_id, a.lo, a.hi, a.proven_ta_i32))
                .collect::<Vec<_>>(),
            store_receivers
        );
    }
    let eligible: std::collections::HashSet<u32> =
        arrays.iter().map(|array| array.array_id).collect();
    // The walk above took every indexed local for a tested array. The region
    // tests the ones kept; another read (an array of objects, a rebound local)
    // is an ordinary access whose value may run program code when it is
    // converted, so the region ends before the first such statement.
    if let Some(unproven) = first_unproven_statement(ctx, &stmts[..len], &eligible) {
        super::loops::trace_unproven_region(ctx);
        return try_match_masked_window_region(ctx, &stmts[..unproven]);
    }
    let mut reads = 0usize;
    for stmt in &stmts[..len] {
        if let Stmt::Expr(expr) = stmt {
            reads += count_masked_reads(expr, &eligible);
        }
    }
    if reads < REGION_MIN_TRACKED_READS {
        return None;
    }

    // Flow-ordered fast-copy type refinements. A refinement lands strictly
    // AFTER its statement: the statement's own RHS may read the local's
    // pre-write (possibly non-number) value and must keep coercing
    // semantics; every later statement may assume Number. A subsequent
    // write we cannot prove numeric restores the original type.
    let mut refinements = Vec::new();
    let mut refined: std::collections::HashSet<u32> = std::collections::HashSet::new();
    // Only plain stack locals whose static type is not already numeric are
    // worth refining (boxed/captured storage keeps its own access lowering).
    let refinable = |ctx: &FnCtx<'_>, id: u32| {
        ctx.locals.contains_key(&id)
            && !ctx.boxed_vars.contains(&id)
            && !ctx.closure_captures.contains_key(&id)
            && !matches!(
                ctx.local_type_hint(&id),
                Some(perry_hir::types::Type::Number | perry_hir::types::Type::Int32)
            )
    };
    for (offset, stmt) in stmts[..len].iter().enumerate() {
        match stmt {
            Stmt::Expr(Expr::LocalSet(id, value)) => {
                if expr_is_number_under(ctx, &refined, &eligible, value) {
                    if refinable(ctx, *id) && refined.insert(*id) {
                        refinements.push(RegionRefinement {
                            stmt_offset: offset,
                            local_id: *id,
                            set_number: true,
                            as_i32: false,
                        });
                    }
                } else if refined.remove(id) {
                    refinements.push(RegionRefinement {
                        stmt_offset: offset,
                        local_id: *id,
                        set_number: false,
                        as_i32: false,
                    });
                }
            }
            // `x++` on a BigInt yields a BigInt (ToNumeric, not ToNumber) —
            // an Update proves nothing about the local's type. If the local
            // was previously refined, the refinement stays valid (++ on a
            // number is a number); an unrefined local stays unrefined.
            Stmt::Expr(Expr::Update { .. }) => {}
            _ => {}
        }
    }

    // #6794 follow-up (a): promote a Number refinement to an i32-slot refinement
    // when the local's EVERY in-region write is strictly-i32-bounded AND it is
    // never un-refined (no `set_number == false` entry). "Never un-refined"
    // guarantees every write after the first stays i32-lowerable, so the
    // region-scoped i32 shadow slot the ta_i32 copy binds is maintained by every
    // write and never reads back a stale value. The un-refined case is left as
    // an ordinary Number refinement (f64), preserving today's behaviour.
    let i32_write_locals = region_i32_bounded_write_locals(&stmts[..len]);
    let un_refined: std::collections::HashSet<u32> = refinements
        .iter()
        .filter(|r| !r.set_number)
        .map(|r| r.local_id)
        .collect();
    for refinement in refinements.iter_mut() {
        if refinement.set_number
            && i32_write_locals.contains(&refinement.local_id)
            && !un_refined.contains(&refinement.local_id)
        {
            refinement.as_i32 = true;
        }
    }

    Some(MaskedWindowRegion {
        len,
        arrays,
        refinements,
    })
}

/// Which copy of the region is lowered.
#[derive(Clone, Copy)]
pub(crate) struct RegionCopy {
    pub(crate) scope_id: u32,
    pub(crate) privatize: bool,
    pub(crate) enable_i32: bool,
}

/// Lower one copy of the region, mirroring `lower_stmts_inner`'s per-statement
/// bookkeeping (shadow-slot clears at the original statement indices). Fast
/// copies pass the region's flow-ordered type `refinements`; each lands
/// strictly AFTER its statement (the statement's own RHS may read the
/// pre-write, possibly non-number value) and every original type is restored
/// before returning, so the next copy — and everything after the region —
/// sees the untouched static types.
fn lower_region_copy(
    ctx: &mut FnCtx<'_>,
    region_stmts: &[Stmt],
    base_idx: usize,
    emit_shadow_clears: bool,
    refinements: &[RegionRefinement],
    RegionCopy {
        scope_id,
        privatize,
        enable_i32,
    }: RegionCopy,
) -> Result<()> {
    // Locals refined to Number and never un-refined for the rest of the
    // region. When `privatize` holds (no enclosing `try` — an exception
    // unwinds the whole frame, so a stale original slot is unobservable),
    // the fast copy moves each such local into a FRESH entry alloca at its
    // refinement point and copies the value back at region end. The original
    // slot's address escaped through `js_shadow_slot_bind`, which blocks
    // LLVM from promoting it to a register; the private slot never escapes,
    // so the whole call-free region SROAs into register-resident bit-mixing
    // chains (the bcryptjs `_encipher` win).
    let unset_ids: std::collections::HashSet<u32> = refinements
        .iter()
        .filter(|refinement| !refinement.set_number)
        .map(|refinement| refinement.local_id)
        .collect();
    let mut privatized: Vec<(u32, String)> = Vec::new();
    let mut saved: Vec<(u32, Option<perry_hir::types::Type>)> = Vec::new();
    let mut saved_ids: std::collections::HashSet<u32> = std::collections::HashSet::new();
    // #6794 follow-up (a): region-scoped i32 shadow slots this copy bound into
    // `ctx.i32_counter_slots` (ta_i32 copy only). Removed at copy end so the
    // plain_f64 / slow copies — which share `ctx.i32_counter_slots` — never see
    // an untyped-array masked read as an i32 source (their reads are f64, so a
    // leaked slot would be maintained by no write and read back stale).
    let mut bound_i32: Vec<u32> = Vec::new();
    let mut result = Ok(());
    'stmts: for (offset, stmt) in region_stmts.iter().enumerate() {
        result = lower_stmt(ctx, stmt);
        if result.is_err() || ctx.block().is_terminated() {
            break;
        }
        if emit_shadow_clears {
            emit_shadow_clears_after_stmt(ctx, base_idx + offset);
            if ctx.block().is_terminated() {
                break 'stmts;
            }
        }
        for refinement in refinements {
            if refinement.stmt_offset != offset {
                continue;
            }
            let id = refinement.local_id;
            let set_number = refinement.set_number;
            if saved_ids.insert(id) {
                // Save the map entry itself. The active masked-window guard is
                // the value proof; the whole-region reassignment set would
                // intentionally hide this scoped refinement.
                saved.push((id, ctx.local_type_hint(&id).cloned()));
            }
            if set_number {
                ctx.local_types.insert(id, perry_hir::types::Type::Number);
                // The local now provably holds a number for the rest of the
                // copy (or until an unset): it joins this copy's Number-local
                // scope, the one set `type_analysis::local_is_number` answers
                // from. Its shadow slot is cleared once and the per-statement
                // shadow updates are suppressed — numbers need no GC root, and
                // the region admits no statement that could store a pointer
                // while suppressed. When the statement's own shadow update
                // already emitted a clear (its RHS was a known non-pointer
                // shape), don't emit a second one.
                let admitted = ctx.receiver_descriptors.admit_number_local(scope_id, id);
                if let Some(slot_idx) = ctx.shadow_slot_map.get(&id).copied()
                    && admitted
                {
                    let already_cleared = matches!(
                        stmt,
                        Stmt::Expr(Expr::LocalSet(_, rhs))
                            if crate::expr::expr_is_known_non_pointer_shadow_value(ctx, rhs)
                    );
                    if !already_cleared {
                        crate::expr::emit_shadow_slot_clear(ctx, slot_idx);
                    }
                    // #6794 (b): the slot now holds 0 and suppression blocks
                    // every further write to it, so record it — each later
                    // per-statement clear of this slot is a redundant
                    // `js_shadow_slot_set(slot, 0)` TLS hit we now skip.
                    ctx.suppressed_cleared_shadow_slots.insert(slot_idx);
                }
                if privatize
                    && !unset_ids.contains(&id)
                    && let Some(original_slot) = ctx.locals.get(&id).cloned()
                {
                    let private_slot = ctx.func.alloca_entry(DOUBLE);
                    let current = ctx.block().load(DOUBLE, &original_slot);
                    ctx.block().store(DOUBLE, &current, &private_slot);
                    ctx.locals.insert(id, private_slot);
                    privatized.push((id, original_slot));
                }
                // #6794 follow-up (a): bind a region-scoped i32 shadow slot so
                // this local's `>>>`/`&`/`^`/`| 0` chain lowers to native i32
                // (tower-free) for the rest of the ta_i32 copy — the
                // disqualified-init (`l = lr[off]`) locals never earn one
                // statically. Seed it from the just-written value, which is a
                // true signed i32 (every in-region write is strictly-i32-bounded,
                // guaranteed by `as_i32`), so `fptosi` is exact. `LocalSet`'s i32
                // path (`literals_vars.rs`) then maintains BOTH the i32 slot and
                // the double shadow on every later write, so the double slot the
                // slot is dropped back to at copy end stays correct.
                if enable_i32
                    && refinement.as_i32
                    && !ctx.i32_counter_slots.contains_key(&id)
                    && let Some(slot) = ctx.locals.get(&id).cloned()
                {
                    let i32_slot = ctx.func.alloca_entry(I32);
                    let current = ctx.block().load(DOUBLE, &slot);
                    let as_i32 = ctx.block().fptosi(DOUBLE, &current, I32);
                    ctx.block().store(I32, &as_i32, &i32_slot);
                    ctx.i32_counter_slots.insert(id, i32_slot);
                    bound_i32.push(id);
                }
            } else {
                // Restore the pre-region type for the rest of this copy.
                match saved.iter().find(|(saved_id, _)| *saved_id == id) {
                    Some((_, Some(original))) => {
                        ctx.local_types.insert(id, original.clone());
                    }
                    _ => {
                        ctx.local_types.remove(&id);
                    }
                }
                // The statement just lowered stored a value we can no longer
                // prove numeric while its shadow update was suppressed —
                // re-bind the slot from the local's current value so GC sees
                // it again.
                if ctx.receiver_descriptors.withdraw_number_local(scope_id, id)
                    && let Some(slot_idx) = ctx.shadow_slot_map.get(&id).copied()
                {
                    // #6794 (b): suppression ended — later clears of this slot
                    // are real again, so stop skipping them.
                    ctx.suppressed_cleared_shadow_slots.remove(&slot_idx);
                    if let Some(local_slot) = ctx.locals.get(&id).cloned() {
                        crate::expr::emit_shadow_slot_bind_for_local(ctx, id);
                        let current = ctx.block().load(DOUBLE, &local_slot);
                        let bits = ctx.block().bitcast_double_to_i64(&current);
                        ctx.block().call_void(
                            "js_shadow_slot_set",
                            &[(I32, &slot_idx.to_string()), (I64, &bits)],
                        );
                    }
                }
            }
        }
    }
    // Copy privatized values back into the original (shadow-visible) slots
    // and restore the binding map — post-region code reads the originals.
    for (id, original_slot) in &privatized {
        if result.is_ok()
            && !ctx.block().is_terminated()
            && let Some(private_slot) = ctx.locals.get(id).cloned()
        {
            let value = ctx.block().load(DOUBLE, &private_slot);
            ctx.block().store(DOUBLE, &value, original_slot);
        }
        ctx.locals.insert(*id, original_slot.clone());
    }
    // #6794 follow-up (a): drop this copy's region-scoped i32 shadow slots so
    // the plain_f64 / slow copies (which share `ctx.i32_counter_slots`) fall back
    // to their own lowering. Every write maintained the double slot, so
    // post-region reads read the correct value there.
    for id in &bound_i32 {
        ctx.i32_counter_slots.remove(id);
    }
    // Drop any still-active admissions before leaving the copy — the slow
    // copy and post-region code use the ordinary shadow protocol. The caller's
    // `dematerialize_scope` ends the scope too; this keeps the copy's own
    // bookkeeping closed on the early-return paths.
    for (id, _) in &saved {
        ctx.receiver_descriptors
            .withdraw_number_local(scope_id, *id);
    }
    // #6794 (b): the redundant-clear skip set is scoped to this copy; drop it so
    // the next copy / post-region code emits real clears again.
    ctx.suppressed_cleared_shadow_slots.clear();
    for (id, original) in saved {
        match original {
            Some(original) => {
                ctx.local_types.insert(id, original);
            }
            None => {
                ctx.local_types.remove(&id);
            }
        }
    }
    result
}

/// Emit the versioned region: TA probe chain → `ta_i32` fast copy, plain
/// dense-window guard chain → `plain_f64` fast copy, else the slow copy.
///
/// A fast copy behind a test is entered only when its emitted calls are leaves
/// ([`super::loops::enter_only_if_leaf`]). The copy over proven views has no
/// test to outlive: that storage never moves and its length is fixed.
pub(super) fn lower_masked_window_region(
    ctx: &mut FnCtx<'_>,
    region_stmts: &[Stmt],
    base_idx: usize,
    emit_shadow_clears: bool,
    region: &MaskedWindowRegion,
) -> Result<()> {
    // Phase 2: when EVERY region array is compile-time-proven ta_i32 (spec-ABI
    // `TaPtr` params, literal-length local views), the runtime classification
    // is a foregone conclusion — emit ONE fast copy straight-line: no probe
    // calls, no plain/slow copies, no branches, no merge. The data pointer
    // comes from the entry-hoisted view slot (stable: typed-array storage
    // never moves and the region admits no reassignment of the binding).
    if region.arrays.iter().all(|array| array.proven_ta_i32) {
        let ta_scope_id = ctx.next_loop_proof_scope_id();
        for array in &region.arrays {
            let view = ctx
                .receiver_descriptors
                .buffer_view(array.array_id)
                .cloned()
                .expect("proven region array must have a view slot");
            let data_ptr_val = ctx.block().load(crate::types::PTR, &view.data_slot);
            let data_i64 = ctx.block().ptrtoint(&data_ptr_val, I64);
            ctx.receiver_descriptors
                .materialize_masked_window_array(MaskedWindowArrayFact {
                    array_local_id: array.array_id,
                    scope_id: ta_scope_id,
                    guard_id: "masked_region_ta_i32_proven".to_string(),
                    min_idx: array.lo,
                    max_idx_exclusive: array.hi + 1,
                    values_i32: true,
                    allows_stores: false,
                    elements_slot: None,
                    elem: MaskedWindowElem::TaI32 { data_ptr: data_i64 },
                });
        }
        let privatize = ctx.try_depth == 0;
        let result = lower_region_copy(
            ctx,
            region_stmts,
            base_idx,
            emit_shadow_clears,
            &region.refinements,
            RegionCopy {
                scope_id: ta_scope_id,
                privatize,
                enable_i32: true,
            },
        );
        ctx.receiver_descriptors.dematerialize_scope(ta_scope_id);
        return result;
    }

    let ta_pre_idx = ctx.new_block("masked_region.ta_i32.preheader");
    let try_plain_idx = ctx.new_block("masked_region.try_plain");
    let plain_pre_idx = ctx.new_block("masked_region.plain_f64.preheader");
    let slow_pre_idx = ctx.new_cold_block("masked_region.slow");
    let merge_idx = ctx.new_block("masked_region.merge");
    let ta_pre_label = ctx.block_label(ta_pre_idx);
    let try_plain_label = ctx.block_label(try_plain_idx);
    let plain_pre_label = ctx.block_label(plain_pre_idx);
    let slow_pre_label = ctx.block_label(slow_pre_idx);
    let merge_label = ctx.block_label(merge_idx);

    // TA tier probe: every eligible array must classify as an Int32Array
    // covering its window. Kind code 1 = MASKED_WINDOW_TA_KIND_I32 (see
    // perry-runtime/src/typed_feedback.rs).
    let mut all_i32: Option<String> = None;
    for array in &region.arrays {
        let arr_box = lower_expr(ctx, &Expr::LocalGet(array.array_id))?;
        let feedback_site_id = emit_typed_feedback_register_site(
            ctx,
            TypedFeedbackKind::ArrayElement,
            "array[masked_region_ta_probe]",
            TypedFeedbackContract::masked_window_ta_probe(),
        );
        let kind = ctx.block().call(
            I32,
            "js_typed_feedback_masked_window_ta_kind",
            &[
                (I64, &feedback_site_id),
                (DOUBLE, &arr_box),
                (I32, &array.lo.to_string()),
                (I32, &(array.hi + 1).to_string()),
            ],
        );
        let is_i32 = ctx.block().icmp_eq(I32, &kind, "1");
        all_i32 = Some(match all_i32 {
            None => is_i32,
            Some(prev) => ctx.block().and(I1, &prev, &is_i32),
        });
    }
    let all_i32 = all_i32.expect("region matcher requires >= 1 eligible array");
    ctx.block()
        .cond_br(&all_i32, &ta_pre_label, &try_plain_label);

    // Plain tier: the dense window guard (hole-free, raw-f64) — O(1) once the
    // RawF64 layout flag is set.
    ctx.current_block = try_plain_idx;
    let mut all_plain: Option<String> = None;
    for array in &region.arrays {
        let arr_box = lower_expr(ctx, &Expr::LocalGet(array.array_id))?;
        let feedback_site_id = emit_typed_feedback_register_site(
            ctx,
            TypedFeedbackKind::ArrayElement,
            "array[masked_region_plain]",
            TypedFeedbackContract::packed_f64_array_loop(),
        );
        let guard_i32 = ctx.block().call(
            I32,
            "js_typed_feedback_packed_f64_range_loop_guard_dense",
            &[
                (I64, &feedback_site_id),
                (DOUBLE, &arr_box),
                (I32, &array.lo.to_string()),
                (I32, &(array.hi + 1).to_string()),
            ],
        );
        let guard_ok = ctx.block().icmp_ne(I32, &guard_i32, "0");
        all_plain = Some(match all_plain {
            None => guard_ok,
            Some(prev) => ctx.block().and(I1, &prev, &guard_ok),
        });
    }
    let all_plain = all_plain.expect("region matcher requires >= 1 eligible array");
    ctx.block()
        .cond_br(&all_plain, &plain_pre_label, &slow_pre_label);

    // ta_i32 fast copy: hoist each array's element-0 pointer, then bare
    // `load i32` element reads (values_i32 keeps bit-mixing chains in i32).
    ctx.current_block = ta_pre_idx;
    let mut hoisted: Vec<(u32, String)> = Vec::new();
    for array in &region.arrays {
        let arr_box = lower_expr(ctx, &Expr::LocalGet(array.array_id))?;
        let data_ptr = ctx.block().call(
            I64,
            "js_typed_array_masked_window_data_ptr",
            &[(DOUBLE, &arr_box)],
        );
        hoisted.push((array.array_id, data_ptr));
    }
    let ta_scope_id = ctx.next_loop_proof_scope_id();
    for (array, (arr_id, data_ptr)) in region.arrays.iter().zip(hoisted) {
        ctx.receiver_descriptors
            .materialize_masked_window_array(MaskedWindowArrayFact {
                array_local_id: arr_id,
                scope_id: ta_scope_id,
                guard_id: "masked_region_ta_i32".to_string(),
                min_idx: array.lo,
                max_idx_exclusive: array.hi + 1,
                values_i32: true,
                allows_stores: false,
                elements_slot: None,
                elem: MaskedWindowElem::TaI32 { data_ptr },
            });
    }
    let privatize = ctx.try_depth == 0;
    let copy = super::loops::begin_straight_copy(ctx, "masked_region.ta_i32.body");
    super::loops::lower_checked_copy(ctx, |ctx| {
        lower_region_copy(
            ctx,
            region_stmts,
            base_idx,
            emit_shadow_clears,
            &region.refinements,
            RegionCopy {
                scope_id: ta_scope_id,
                privatize,
                // ta_i32 copy: masked reads are native i32, so bind region-scoped i32
                // shadow slots and keep the whole bit-mixing chain out of the ToInt32
                // towers (#6794 follow-up (a)).
                enable_i32: true,
            },
        )
    })?;
    super::loops::enter_only_if_leaf(ctx, copy, "region_ta", base_idx as u32, &slow_pre_label);
    ctx.receiver_descriptors.dematerialize_scope(ta_scope_id);
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    // plain_f64 fast copy: bare raw-f64 window loads on the boxed handle.
    ctx.current_block = plain_pre_idx;
    let plain_scope_id = ctx.next_loop_proof_scope_id();
    for array in &region.arrays {
        ctx.receiver_descriptors
            .materialize_masked_window_array(MaskedWindowArrayFact {
                array_local_id: array.array_id,
                scope_id: plain_scope_id,
                guard_id: "masked_region_plain_f64".to_string(),
                min_idx: array.lo,
                max_idx_exclusive: array.hi + 1,
                values_i32: false,
                allows_stores: false,
                elements_slot: None,
                elem: MaskedWindowElem::PlainF64,
            });
    }
    let copy = super::loops::begin_straight_copy(ctx, "masked_region.plain_f64.body");
    super::loops::lower_checked_copy(ctx, |ctx| {
        lower_region_copy(
            ctx,
            region_stmts,
            base_idx,
            emit_shadow_clears,
            &region.refinements,
            RegionCopy {
                scope_id: plain_scope_id,
                privatize,
                // plain_f64 copy: masked reads are f64, so an i32 shadow slot would be
                // maintained by no write — keep the ordinary Number lowering here.
                enable_i32: false,
            },
        )
    })?;
    super::loops::enter_only_if_leaf(ctx, copy, "region", base_idx as u32, &slow_pre_label);
    ctx.receiver_descriptors.dematerialize_scope(plain_scope_id);
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    // Slow copy: the untouched per-access lowering, original static types.
    ctx.current_block = slow_pre_idx;
    // The slow copy admits nothing (no refinements); its scope stays empty.
    let slow_scope_id = ctx.next_loop_proof_scope_id();
    lower_region_copy(
        ctx,
        region_stmts,
        base_idx,
        emit_shadow_clears,
        &[],
        RegionCopy {
            scope_id: slow_scope_id,
            privatize: false,
            enable_i32: false,
        },
    )?;
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    ctx.current_block = merge_idx;
    Ok(())
}
