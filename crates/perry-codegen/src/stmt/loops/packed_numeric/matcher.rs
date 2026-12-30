//! Matching a `for` loop to the packed numeric versioned shape.

use super::*;
use crate::expr::PackedNumericLoopKind;
use crate::stmt::stable_packed_accumulator::ProvenReads;

#[derive(Clone)]
pub(in crate::stmt::loops) struct PackedF64VersionedLoop {
    pub(in crate::stmt::loops) counter_id: u32,
    pub(in crate::stmt::loops) array_id: u32,
    pub(in crate::stmt::loops) array_kind: PackedNumericLoopKind,
    /// The locals the body was judged with as Numbers
    /// ([`clone_body::CloneScope::numbers`]): what the preheader must test.
    pub(in crate::stmt::loops) numbers: std::collections::BTreeSet<u32>,
}

/// Diagnostic for `match_packed_f64_versioned_loop`'s rejection points.
///
/// The admission decision is a chain of independent conditions, and when a loop
/// unexpectedly stays on the generic path there is no way to tell WHICH one
/// declined it by reading the code — three separate attempts on #9151 each
/// found a different gate by guessing. `PERRY_PACKED_LOOP_TRACE=1` prints the
/// reason instead, turning that into one run.
pub(in crate::stmt::loops) fn packed_loop_reject(
    reason: &'static str,
) -> Option<PackedF64VersionedLoop> {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var("PERRY_PACKED_LOOP_TRACE").as_deref() == Ok("1")) {
        eprintln!("[packed-loop] rejected: {reason}");
    }
    None
}

pub(super) fn match_packed_f64_versioned_loop(
    ctx: &FnCtx<'_>,
    init: Option<&perry_hir::Stmt>,
    condition: Option<&perry_hir::Expr>,
    update: Option<&perry_hir::Expr>,
    body: &[Stmt],
    proven_record_counter: bool,
) -> Option<PackedF64VersionedLoop> {
    if !ctx.pending_labels.is_empty() {
        return packed_loop_reject("pending_labels");
    }
    // Check mode: a loop kept by a named length is witnessed in the
    // ordinary loop's condition block only (`named_len`).
    let unwitnessed = |hoist: &LengthHoist| hoist.named && crate::verify_facts::enabled();
    // The length walker does not ask whether the body runs program code
    // (`crate::quiet`): `clone_body_is_proven` below does, for every body this
    // match admits.
    let ordinary_hoist = condition
        .and_then(|cond| classify_for_length_hoist_impl(ctx, cond, update, body, false, false))
        .filter(|hoist| !unwitnessed(hoist));
    let hoist = ordinary_hoist
        .or_else(|| {
            condition
                .and_then(|cond| {
                    classify_for_length_hoist_impl(ctx, cond, update, body, true, false)
                })
                .filter(|hoist| !unwitnessed(hoist))
        })
        .or_else(|| {
            // #9253 flagged this as the one SILENT gate in the matcher: a loop
            // whose bound is not `arr.length` exits here before any of the named
            // rejects below can fire, which made every literal- or param-bounded
            // loop invisible to the trace.
            let _ = packed_loop_reject("no_length_hoist");
            None
        })?;
    if !matches!(hoist.op, perry_hir::CompareOp::Lt) || hoist.lhs_addend != 0 {
        return packed_loop_reject("compare_op_not_lt");
    }
    if (!ctx.integer_locals.contains(&hoist.counter_id) && !proven_record_counter)
        || !loop_counter_bounds_are_safe(ctx, hoist.counter_id, update, body)
        || !loop_counter_entry_i32_range_is_safe(init, hoist.counter_id)
    {
        return packed_loop_reject("counter_not_integer");
    }
    // The walkers below name the accesses; whether the body can invalidate the
    // entry guard (an operand's `valueOf`, an allocation) is one question for
    // all of them.
    let (clone_body_is_proven, numbers) = {
        let arrays = std::collections::BTreeSet::from([hoist.arr_id]);
        // `assert_tested_as_judged` holds the lowering to this set.
        let numbers = clone_body::clone_numbers(
            ctx,
            body,
            &arrays,
            hoist.counter_id,
            ProvenReads {
                offset_reads_inlined: false,
                masked_reads_validated: false,
                affine_reads: false,
                foreign_reads_tested: true,
            },
        );
        let proven = clone_body::statements_are_proven(
            ctx,
            body,
            &clone_body::CloneScope {
                arrays: &arrays,
                counter: Some(hoist.counter_id),
                length_of: &[hoist.arr_id],
                numbers: &numbers,
            },
        );
        (proven, numbers)
    };
    let store_array_kind =
        supported_packed_numeric_loop_store_kind(ctx, body, hoist.arr_id, hoist.counter_id);
    // A call-free READ body earns the same relaxation the store arm below
    // documents: the entry guard revalidates the actual receiver/layout and
    // the matched body cannot call out or invalidate it, so the conservative
    // whole-function materialization hazard (tripped by the very
    // `new Array(n).fill(0)` construction calls that build these buffers) is
    // not load-bearing. A wrong static hint is one failed guard -> slow
    // clone, never a wrong answer.
    let read_body_is_safe = store_array_kind.is_none()
        && body
            .iter()
            .all(|stmt| stmt_is_packed_f64_loop_safe(ctx, stmt, hoist.arr_id, hoist.counter_id))
        && exit_reads_precede_carried_writes(condition, body, hoist.arr_id, hoist.counter_id);
    if !clone_body_is_proven {
        if store_array_kind.is_some() || read_body_is_safe {
            clone_body::trace_unproven(ctx, "numeric", hoist.counter_id);
        }
        return packed_loop_reject("operand_not_proven");
    }
    // The relaxed classifier above once served only the exact guarded store
    // loop; call-free read bodies now qualify by the argument above. Every
    // other body keeps the ordinary materialization-hazard gate.
    if ordinary_hoist.is_none() && store_array_kind.is_none() && !read_body_is_safe {
        return packed_loop_reject("body_not_admissible");
    }
    let binding_is_eligible = if store_array_kind.is_some() || read_body_is_safe {
        // A helper call that produced the binding marks it with the
        // conservative whole-function materialization hazard. For this exact
        // store-loop shape that history is irrelevant: the entry guard
        // validates the current receiver/layout, and the matched body cannot
        // call out, escape an alias, grow the array, or otherwise invalidate
        // the guard before the loop completes.
        packed_loop_array_binding_storage_is_addressable(ctx, hoist.arr_id)
            && !ctx.scalar_replaced_arrays.contains_key(&hoist.arr_id)
    } else {
        packed_loop_array_binding_is_eligible(ctx, hoist.arr_id)
    };
    if !binding_is_eligible {
        return packed_loop_reject("binding_not_eligible");
    }
    let array_kind = if let Some(store_array_kind) = store_array_kind {
        // The accepted store body is exactly `arr[i] = <numeric expression>`
        // with an in-bounds `i < arr.length` induction variable. It contains
        // no calls, alias writes, growth, or other side effects, and the
        // runtime loop-entry guard revalidates the actual array/layout before
        // entering the raw-slot clone. Requiring a whole-function no-alias
        // provenance fact here therefore rejected safe arrays returned by
        // helpers (the common `const arr = buildArray()` shape) even though
        // nothing can invalidate the guarded layout inside this loop.
        store_array_kind
    } else if ctx.native_facts.proves_packed_i32_array(hoist.arr_id)
        && local_is_int32_array(ctx, hoist.arr_id)
    {
        PackedNumericLoopKind::I32
    } else if ctx.native_facts.proves_packed_u32_array(hoist.arr_id)
        && local_is_u32_array(ctx, hoist.arr_id)
    {
        PackedNumericLoopKind::U32
    } else if ctx.native_facts.proves_packed_f64_array(hoist.arr_id) || read_body_is_safe {
        // Same relaxation as the binding gate above: for a call-free read
        // body the F64 guard re-proves the packed layout at entry, so the
        // whole-function provenance fact is a hint, not a requirement. (The
        // declared number-array check below still applies; a mis-hinted
        // non-packed array fails the guard into the slow clone.)
        PackedNumericLoopKind::F64
    } else {
        return packed_loop_reject("array_kind_unknown");
    };
    if !proven_record_counter && !local_is_number_array(ctx, hoist.arr_id) {
        return packed_loop_reject("guard_emit_declined");
    }
    let body_is_supported = store_array_kind.is_some() || read_body_is_safe;
    if !body_is_supported {
        return packed_loop_reject("body_not_supported");
    }
    Some(PackedF64VersionedLoop {
        counter_id: hoist.counter_id,
        array_id: hoist.arr_id,
        array_kind,
        numbers,
    })
}
