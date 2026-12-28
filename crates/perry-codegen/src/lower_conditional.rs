//! Conditional and logical expression lowering.
//!
//! Contains `lower_conditional` (ternary), `lower_logical` (&&/||/??),
//! and `lower_truthy` (truthiness test).

#[path = "lower_conditional_array_record.rs"]
pub(crate) mod array_record;
#[path = "lower_conditional_numeric_schedule.rs"]
mod numeric_schedule;
#[cfg(test)]
#[path = "lower_conditional_truthy_tests.rs"]
mod string_truthy_tests;
use anyhow::Result;
use perry_hir::{Expr, LogicalOp};

use crate::expr::{lower_expr, lower_expr_value, FnCtx};
use crate::native_value::{materialize_js_value, MaterializationReason, NativeRep};
use crate::type_analysis::{
    expr_may_return_boxed_value_from_raw_f64_fallback, is_bool_expr, is_numeric_expr,
};
use crate::types::{DOUBLE, I1, I32, I64};

/// #8885: the quiet-NaN prefix mask, as the i64 literal codegen emits.
/// Defined locally to keep this lowering independent of `expr::compare`.
const QNAN_PREFIX_I64: &str = "9221120237041090560";

/// Convert a lowered condition value to an `i1` for `cond_br`.
///
/// Fast path 1 (numeric): if the expression is statically a numeric
/// double, emit `fcmp one cond, 0.0` (5-cycle ALU op).
///
/// Fast path 2 (NaN-boxed bool): if the expression is a `Compare` /
/// `Logical` / `Bool` / known-bool local, the lowered value is the
/// NaN-tagged `TAG_TRUE` / `TAG_FALSE` bit pattern. Inline the
/// truthiness check as `bitcast → icmp ne TAG_FALSE` (2 ALU ops, no
/// function call). This is the **dominant cost** in tight loops where
/// the loop condition is `i < N` — without this fast path, every
/// iteration calls `js_is_truthy` which prevents LLVM from
/// constant-propagating / hoisting the comparison.
///
/// Slow path: for everything else (strings, objects, unions),
/// dispatch through `js_is_truthy(double) -> i32` which inspects the
/// NaN tag to handle null/undefined/false correctly. The slow path is
/// a function call but produces correct results across the entire JS
/// truthiness table.
pub(crate) fn lower_truthy(ctx: &mut FnCtx<'_>, cond_val: &str, cond_expr: &Expr) -> String {
    // A local or a field read the whole-program facts prove a Boolean
    // (`expr::booleans`): a proof about the values, not the annotation.
    if let Some(truthy) = crate::expr::booleans::truthy(ctx, cond_val, cond_expr) {
        return truthy;
    }
    if crate::type_analysis::string_value_is_runtime_guaranteed(ctx, cond_expr) {
        return lower_proven_string_truthy(ctx, cond_val);
    }
    if is_numeric_expr(ctx, cond_expr)
        && !expr_may_return_boxed_value_from_raw_f64_fallback(ctx, cond_expr)
        // Keep bare binding truthiness independent of binding-level type
        // evidence, including any future provenance extensions. Constructed
        // numeric expressions stay inline; slot values use the total runtime
        // predicate (#7846).
        && !matches!(cond_expr, Expr::LocalGet(_))
    {
        return ctx.block().fcmp("one", cond_val, "0.0");
    }
    // A specialized body's Boolean-guarded parameter: the public entry admitted
    // only `TAG_TRUE | TAG_FALSE`, and `stable_local_type_proof` answers only
    // while no write anywhere in the body (nested closures included) can have
    // replaced it. That is a runtime proof about the value in the slot, not
    // the erased annotation #7846 excludes below.
    if let Expr::LocalGet(id) = cond_expr {
        if ctx.spec_bool_params.contains(id)
            && matches!(
                ctx.stable_local_type_proof(id),
                Some(perry_hir::types::Type::Boolean)
            )
        {
            let blk = ctx.block();
            let bits = blk.bitcast_double_to_i64(cond_val);
            return blk.icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64);
        }
    }
    if is_bool_expr(ctx, cond_expr) && !matches!(cond_expr, Expr::LocalGet(_)) {
        // The lowered cond_val is *normally* NaN-boxed TAG_TRUE or TAG_FALSE,
        // but for optional `boolean` parameters that the caller didn't pass,
        // codegen pads the missing arg with TAG_UNDEFINED at the call site
        // (see `lower_call.rs::pad with TAG_UNDEFINED`). Pre-fix the
        // `bits != TAG_FALSE` shortcut treated TAG_UNDEFINED as truthy —
        // `if (optionalFlag)` for `optionalFlag: boolean | undefined`
        // unconditionally took the truthy branch on `undefined`, even
        // though JS truthiness says `if (undefined)` is falsy. ECS
        // sync-hotpath / perf-comprehensive crashed on this because
        // `world.query([Position])` (single-arg) dispatched into the
        // `includeComponents=true` overload variant — the function returned
        // an `Array<{entity, components}>` of length 0 and downstream
        // assertions on the entity count fired.
        //
        // A bare local is also excluded above: a declared `boolean` can hold
        // any runtime value, so its annotation may select this predicate but
        // cannot license a tag equality as the answer.
        //
        // Use `bits == TAG_TRUE` instead, which is also two ALU ops and
        // correctly reports `false` for both TAG_FALSE and TAG_UNDEFINED.
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(cond_val);
        return blk.icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64);
    }
    // Dynamic value: decide the bit-decidable shapes inline and keep the
    // runtime predicate for the rest. A plain (non-NaN, untagged) double is
    // truthy iff it is non-zero; `true`/`false`/`undefined`/`null` are single
    // bit patterns. Strings (empty is falsy), BigInt (`0n` is falsy), pointers,
    // handles, int32 boxes, and NaN take `js_is_truthy` exactly as before.
    let bits = ctx.block().bitcast_double_to_i64(cond_val);
    let masked = ctx.block().and(I64, &bits, QNAN_PREFIX_I64);
    let plain = ctx.block().icmp_ne(I64, &masked, QNAN_PREFIX_I64);

    let num_idx = ctx.new_block("truthy.num");
    let tag_idx = ctx.new_block("truthy.tag");
    let slow_idx = ctx.new_cold_block("truthy.slow");
    let merge_idx = ctx.new_block("truthy.merge");
    let num_l = ctx.block_label(num_idx);
    let tag_l = ctx.block_label(tag_idx);
    let slow_l = ctx.block_label(slow_idx);
    let merge_l = ctx.block_label(merge_idx);
    ctx.block().cond_br(&plain, &num_l, &tag_l);

    ctx.current_block = num_idx;
    let num_res = ctx.block().fcmp("one", cond_val, "0.0");
    let num_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = tag_idx;
    // `undefined`, `null`, `false`, `true` are the four consecutive singleton
    // tags `TAG_UNDEFINED..=TAG_TRUE`: one unsigned range test decides all of
    // them and only `true` among them is truthy. (Seven compares before.)
    debug_assert_eq!(crate::nanbox::TAG_UNDEFINED + 3, crate::nanbox::TAG_TRUE);
    let is_true = ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64);
    let singleton_offset = ctx
        .block()
        .sub(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    let decided = ctx.block().icmp_ult(I64, &singleton_offset, "4");
    let tag_pred = ctx.block().label.clone();
    let obj_idx = ctx.new_block("truthy.obj");
    let obj_l = ctx.block_label(obj_idx);
    ctx.block().cond_br(&decided, &merge_l, &obj_l);

    // On the WOULD-BE-SLOW edge only — the singleton compares above decide
    // `true`/`false`/`undefined`/`null` with the exact instruction sequence
    // they always had (widening them measured +0.6% on wolf-ecs: the common
    // tag-arm dependency chain grew for every `if (flag)`). A POINTER_TAG
    // value with a nonzero payload is an object (or array, closure, handle),
    // and objects are unconditionally truthy — mirroring `js_is_truthy`'s
    // POINTER_TAG arm, including its zero-payload falsy case, which stays on
    // the call along with strings (empty is falsy — needs a length load) and
    // BigInt (`0n` is falsy). This is the arm `a.change[e] || (...)` takes on
    // its hit path: the loaded value is an object every time, and it paid the
    // call every time.
    ctx.current_block = obj_idx;
    let top16 = ctx.block().lshr(I64, &bits, "48");
    let is_pointer = ctx
        .block()
        .icmp_eq(I64, &top16, crate::nanbox::POINTER_TAG_TOP16_I64);
    let payload = ctx.block().and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
    let payload_nz = ctx.block().icmp_ne(I64, &payload, "0");
    let obj_truthy = ctx.block().and(I1, &is_pointer, &payload_nz);
    let obj_pred = ctx.block().label.clone();
    ctx.block().cond_br(&obj_truthy, &merge_l, &slow_l);

    ctx.current_block = slow_idx;
    let i32_truthy = ctx.block().call(I32, "js_is_truthy", &[(DOUBLE, cond_val)]);
    let slow_res = ctx.block().icmp_ne(I32, &i32_truthy, "0");
    let slow_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = merge_idx;
    ctx.block().phi(
        I1,
        &[
            (&num_res, &num_pred),
            (&is_true, &tag_pred),
            (&obj_truthy, &obj_pred),
            (&slow_res, &slow_pred),
        ],
    )
}

/// Truthiness of a value proven to be a String (`SHORT_STRING_TAG` or
/// `STRING_TAG`, nothing else): non-empty. An inline string keeps its length
/// in bits 40..47; a heap string keeps its UTF-16 length in the leading `u32`
/// of its `StringHeader`, read through `safe_load_i32_from_ptr`, which answers
/// 0 for a sub-page payload exactly as `js_is_truthy`'s null check does.
pub(crate) fn lower_proven_string_truthy(ctx: &mut FnCtx<'_>, cond_val: &str) -> String {
    let bits = ctx.block().bitcast_double_to_i64(cond_val);
    let top16 = ctx.block().lshr(I64, &bits, "48");
    // Emitted inline for speed; `value/string_word.rs` is the runtime's copy.
    let is_sso = ctx
        .block()
        .icmp_eq(I64, &top16, crate::nanbox::SHORT_STRING_TAG_TOP16_I64);
    let sso_idx = ctx.new_block("strtruthy.sso");
    let heap_idx = ctx.new_block("strtruthy.heap");
    let merge_idx = ctx.new_block("strtruthy.merge");
    let sso_l = ctx.block_label(sso_idx);
    let heap_l = ctx.block_label(heap_idx);
    let merge_l = ctx.block_label(merge_idx);
    ctx.block().cond_br(&is_sso, &sso_l, &heap_l);

    ctx.current_block = sso_idx;
    let len_bits = ctx.block().and(I64, &bits, &(0xFFu64 << 40).to_string());
    let sso_res = ctx.block().icmp_ne(I64, &len_bits, "0");
    let sso_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = heap_idx;
    let handle = ctx.block().and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
    let len = ctx.block().safe_load_i32_from_ptr(&handle);
    let heap_res = ctx.block().icmp_ne(I32, &len, "0");
    let heap_pred = ctx.block().label.clone();
    ctx.block().br(&merge_l);

    ctx.current_block = merge_idx;
    ctx.block()
        .phi(I1, &[(&sso_res, &sso_pred), (&heap_res, &heap_pred)])
}

/// A test consumer needs only truthiness. Logical operands retain JavaScript
/// evaluation order, with an i1 phi rather than a boxed operand-value phi.
pub(crate) fn lower_test(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<String> {
    if let Expr::NamespacePatched(ns) = expr {
        return Ok(crate::builtin_proto::emit_namespace_patched(ctx, ns));
    }
    // A record bound spells a counted loop for admission, but an override
    // only needs IteratorStepValue's done bit. Keep that protocol call out of
    // line and consume its bit directly, without a synthetic Infinity bound.
    if let Expr::Compare {
        op: perry_hir::CompareOp::Lt,
        left,
        right,
        ..
    } = expr
    {
        if let Expr::NativeMethodCall {
            module,
            method,
            args,
            ..
        } = right.as_ref()
        {
            if module == "__perry_runtime"
                && method == "arrayRecordForBound"
                && args.len() == 5
                && matches!((left.as_ref(), &args[2]), (Expr::LocalGet(a), Expr::LocalGet(b)) if a == b)
            {
                if let Some(ready) = crate::array_record_stack::next_test(ctx, args)? {
                    return Ok(ready);
                }
                lower_expr(ctx, &args[4])?;
                let predicate = Expr::Conditional {
                    byte_offset: 0, /*HPOS*/
                    condition: Box::new(args[0].clone()),
                    then_expr: Box::new(Expr::Compare {
                        byte_offset: 0, /*HPOS*/
                        op: perry_hir::CompareOp::Eq,
                        left: Box::new(args[3].clone()),
                        right: Box::new(Expr::Bool(false)),
                    }),
                    else_expr: Box::new(Expr::Compare {
                        byte_offset: 0, /*HPOS*/
                        op: perry_hir::CompareOp::Lt,
                        left: left.clone(),
                        right: Box::new(args[1].clone()),
                    }),
                };
                let value = lower_expr(ctx, &predicate)?;
                let bits = ctx.block().bitcast_double_to_i64(&value);
                return Ok(ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TRUE_I64));
            }
        }
    }
    // N1: a test of two exact int32 chains is one integer compare.
    if let Some(bit) = crate::expr::exact_sum::try_lower_compare(ctx, expr)? {
        return Ok(bit);
    }
    if let Some(bit) = crate::expr::i32_temps::try_lower_compare(ctx, expr)? {
        return Ok(bit);
    }
    // An integer product, sum or difference the intervals bound is compared
    // as integers.
    if let Expr::Compare {
        op, left, right, ..
    } = expr
    {
        if let Some(bit) = crate::expr::int_product::try_lower_compare(ctx, *op, left, right)? {
            return Ok(bit);
        }
    }
    if let Some(bit) = crate::expr::try_lower_compare_chain(ctx, expr)? {
        return Ok(bit);
    }
    if let Expr::Logical {
        op: LogicalOp::And | LogicalOp::Or,
        left,
        right,
        ..
    } = expr
    {
        // Only total primitive comparisons can move across this branch.
        let (left, right) = if matches!(
            expr,
            Expr::Logical {
                op: LogicalOp::And,
                ..
            }
        ) && numeric_schedule::cheap_guard_first(ctx, left, right)
        {
            (right, left)
        } else {
            (left, right)
        };
        let l = lower_test(ctx, left)?;
        let pred = ctx.block().label.clone();
        let rhs = ctx.new_block("test.right");
        let merge = ctx.new_block("test.merge");
        let rhs_label = ctx.block_label(rhs);
        let merge_label = ctx.block_label(merge);
        let is_and = matches!(
            expr,
            Expr::Logical {
                op: LogicalOp::And,
                ..
            }
        );
        if is_and {
            ctx.block().cond_br(&l, &rhs_label, &merge_label);
        } else {
            ctx.block().cond_br(&l, &merge_label, &rhs_label);
        }
        ctx.current_block = rhs;
        let r = lower_test(ctx, right)?;
        let r_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);
        ctx.current_block = merge;
        return Ok(ctx.block().phi(
            I1,
            &[
                (if is_and { "false" } else { "true" }, &pred),
                (&r, &r_pred),
            ],
        ));
    }
    // The truthiness of `c ? a : b` is that of the arm `c` picks: each arm
    // is tested where it is lowered, so an arm's own `i1` (a compare, the
    // for-in deletion check) reaches the branch without a boxed value.
    if let Expr::Conditional {
        condition,
        then_expr,
        else_expr,
        ..
    } = expr
    {
        let c = lower_test(ctx, condition)?;
        let then_b = ctx.new_block("test.then");
        let else_b = ctx.new_block("test.else");
        let merge = ctx.new_block("test.merge");
        let then_label = ctx.block_label(then_b);
        let else_label = ctx.block_label(else_b);
        let merge_label = ctx.block_label(merge);
        ctx.block().cond_br(&c, &then_label, &else_label);
        ctx.current_block = then_b;
        let t = lower_test(ctx, then_expr)?;
        let t_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);
        ctx.current_block = else_b;
        let e = lower_test(ctx, else_expr)?;
        let e_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);
        ctx.current_block = merge;
        return Ok(ctx.block().phi(I1, &[(&t, &t_pred), (&e, &e_pred)]));
    }
    if let Expr::In { property, object } = expr
        && crate::expr::logical_collections::for_in_live::is_for_in_live(ctx, property, object)
    {
        return crate::expr::logical_collections::for_in_live::lower_for_in_live_test(
            ctx, property, object,
        );
    }
    if let Expr::Unary {
        op: perry_hir::UnaryOp::Not,
        operand,
    }
    | Expr::BooleanCoerce(operand) = expr
    {
        let bit = lower_test(ctx, operand)?;
        return Ok(if matches!(expr, Expr::Unary { .. }) {
            ctx.block().xor(I1, &bit, "true")
        } else {
            bit
        });
    }
    // A tested binding is read only for its truthiness.
    if let Expr::LocalGet(id) = expr {
        return crate::expr::with_non_escaping_read(ctx, *id, |ctx| {
            Ok(lower_expr_with_truthy(ctx, expr)?.1)
        });
    }
    if let Expr::ExternFuncRef { name, .. } = expr {
        return crate::expr::with_non_escaping_import(ctx, name, |ctx| {
            Ok(lower_expr_with_truthy(ctx, expr)?.1)
        });
    }
    Ok(lower_expr_with_truthy(ctx, expr)?.1)
}

/// Lower one expression once and return both its ordinary boxed value and its
/// JavaScript truthiness as native `i1`.
///
/// Guarded direct user-method calls may publish a use-sensitive truthiness
/// result: the proven method arm tests a constructively-Boolean return inline,
/// while the dynamic override arm still uses the total runtime predicate.  The
/// boxed SSA-name equality below makes publication compositional — a call in
/// the receiver or an argument cannot impersonate the outer expression.
pub(crate) fn lower_expr_with_truthy(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<(String, String)> {
    if let Some(lowered) = lower_expr_value(ctx, expr)? {
        if matches!(lowered.rep, NativeRep::I1) {
            let truthy = lowered.value.clone();
            let boxed = materialize_js_value(ctx, lowered, MaterializationReason::RuntimeApi);
            return Ok((boxed, truthy));
        }
        let boxed = materialize_js_value(ctx, lowered, MaterializationReason::RuntimeApi);
        let truthy = lower_truthy(ctx, &boxed, expr);
        return Ok((boxed, truthy));
    }

    let saved_request = ctx.truthy_call_result_requested;
    let saved_pending = ctx.pending_truthy_call_result.take();
    ctx.truthy_call_result_requested = true;
    let lowered = lower_expr(ctx, expr);
    let published = ctx.pending_truthy_call_result.take();
    ctx.truthy_call_result_requested = saved_request;
    ctx.pending_truthy_call_result = saved_pending;
    let boxed = lowered?;

    if let Some((published_boxed, truthy)) = published {
        if published_boxed == boxed {
            return Ok((boxed, truthy));
        }
    }
    let truthy = lower_truthy(ctx, &boxed, expr);
    Ok((boxed, truthy))
}

/// Lower `cond ? then_expr : else_expr` to a 4-block CFG with a phi at
/// the merge: condition → conditional cond_br → then → merge ← else.
/// Both then and else are always lowered (no short-circuit), but only one
/// runs at runtime depending on the condition. `value_discarded`: nothing reads
/// the conditional's value, so nothing reads the value of the arm that ran.
pub(crate) fn lower_conditional(
    ctx: &mut FnCtx<'_>,
    condition: &Expr,
    then_expr: &Expr,
    else_expr: &Expr,
    value_discarded: bool,
) -> Result<String> {
    if let Some(args) = array_record::finish_args(condition, then_expr, else_expr) {
        return lower_expr(
            ctx,
            &Expr::NativeMethodCall {
                byte_offset: 0, /*HPOS*/
                module: "__perry_runtime".into(),
                class_name: None,
                object: None,
                method: "arrayRecordFinish".into(),
                args,
            },
        );
    }
    let branch_proofs = crate::lower_call::guarded_discriminant_branch_proofs(ctx, condition);
    let saved_guarded_proof = branch_proofs
        .as_ref()
        .and_then(|(id, _, _)| ctx.snapshot_guarded_proof(id));
    let cond_bool = lower_test(ctx, condition)?;

    let then_idx = ctx.new_block("ternary.then");
    let else_idx = ctx.new_block("ternary.else");
    let merge_idx = ctx.new_block("ternary.merge");

    let then_label = ctx.block_label(then_idx);
    let else_label = ctx.block_label(else_idx);
    let merge_label = ctx.block_label(merge_idx);

    ctx.block().cond_br(&cond_bool, &then_label, &else_label);

    ctx.current_block = then_idx;
    if let Some((id, Some(proof), _)) = branch_proofs.as_ref() {
        ctx.proven_local_types.insert(*id, proof.clone());
    }
    ctx.discard_this_expr = value_discarded;
    let then_val = lower_expr(ctx, then_expr)?;
    let then_int = exact_arm(ctx, &then_val);
    let then_after_label = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    if let Some((id, _, _)) = branch_proofs.as_ref() {
        if let Some(proof) = saved_guarded_proof.as_ref() {
            ctx.proven_local_types.insert(*id, proof.clone());
        } else {
            ctx.proven_local_types.remove(id);
        }
    }

    ctx.current_block = else_idx;
    if let Some((id, _, Some(proof))) = branch_proofs.as_ref() {
        ctx.proven_local_types.insert(*id, proof.clone());
    }
    ctx.discard_this_expr = value_discarded;
    let else_val = lower_expr(ctx, else_expr)?;
    let else_int = exact_arm(ctx, &else_val);
    let else_after_label = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    if let Some((id, _, _)) = branch_proofs.as_ref() {
        if let Some(proof) = saved_guarded_proof {
            ctx.proven_local_types.insert(*id, proof);
        } else {
            ctx.proven_local_types.remove(id);
        }
    }

    ctx.current_block = merge_idx;
    let value = ctx.block().phi(
        DOUBLE,
        &[
            (&then_val, &then_after_label),
            (&else_val, &else_after_label),
        ],
    );
    // R-U32-LANE: exactly one arm ran, and each arm's Number is `sitofp` of
    // its integer, so the conditional's Number is `sitofp` of their phi.
    if let (Some(t), Some(e)) = (then_int, else_int) {
        let blk = ctx.block();
        let int = blk.phi(
            crate::types::I64,
            &[(&t, &then_after_label), (&e, &else_after_label)],
        );
        blk.note_exact_double(&value, &int);
    }
    Ok(value)
}

/// R-U32-LANE: the i64 whose `sitofp` is the arm value `value`, in the arm's
/// last block: the integer recorded beside it (`note_exact_double`), or the
/// sign extension of the i32 this block widened it from.
fn exact_arm(ctx: &mut FnCtx<'_>, value: &str) -> Option<String> {
    if !crate::expr::exact_local::enabled() || ctx.block().is_terminated() {
        return None;
    }
    if let Some(int) = ctx.block().exact_double_source(value) {
        return Some(int);
    }
    let int = ctx.block().signed_i32_source(value)?;
    Some(ctx.block().sext(crate::types::I32, &int, crate::types::I64))
}

/// Lower `a && b` / `a || b` with short-circuit evaluation.
///
/// Pattern (for `&&` — `||` swaps the cond_br targets):
/// ```llvm
///   ; <current>: evaluate left, branch on truthiness
///   %l = <lower left>
///   %lb = fcmp one double %l, 0.0
///   br i1 %lb, label %then, label %merge
/// then:
///   %r = <lower right>
///   br label %merge
/// merge:
///   %result = phi double [ %l, %left_block ], [ %r, %right_block ]
/// ```
///
/// The phi predecessors are captured AFTER lowering each side, because
/// `lower_expr` may itself create new blocks (nested if/logical/etc.) and
/// the actual incoming block is the last block of that subexpression's
/// codegen, not the original entry block we started in.
///
/// `??` (Coalesce) needs runtime null/undefined NaN-tag checks via
/// `js_is_truthy` or a dedicated `js_is_nullish` helper — deferred.
///
/// `value_discarded`: nothing reads the operator's value (`c && (s += x);`).
/// The left operand is still read by the test; the right one's value is not.
pub(crate) fn lower_logical(
    ctx: &mut FnCtx<'_>,
    op: LogicalOp,
    left: &Expr,
    right: &Expr,
    value_discarded: bool,
) -> Result<String> {
    // ?? — nullish coalesce. Inline test: bitcast left to i64, compare
    // against TAG_NULL_I64 and TAG_UNDEFINED_I64. If either matches, the
    // value is "nullish" and we return the right side; otherwise return
    // the left.
    if matches!(op, LogicalOp::Coalesce) {
        // An element read below a dense floor that is a proven Number is
        // never nullish (`proven_array`, PR-C2): the right side never runs.
        if crate::expr::index_get::proven_array::number_in_floor(ctx, left) {
            let l = lower_expr(ctx, left)?;
            crate::expr::index_get::proven_array::coalesce_is_left(ctx, &l)?;
            return Ok(l);
        }
        let l = lower_expr(ctx, left)?;
        let l_block_label = ctx.block().label.clone();
        let blk = ctx.block();
        let l_bits = blk.bitcast_double_to_i64(&l);
        let is_null = blk.icmp_eq(I64, &l_bits, crate::nanbox::TAG_NULL_I64);
        let is_undef = blk.icmp_eq(I64, &l_bits, crate::nanbox::TAG_UNDEFINED_I64);
        let is_nullish = blk.or(crate::types::I1, &is_null, &is_undef);

        let then_idx = ctx.new_block("coalesce.right");
        let merge_idx = ctx.new_block("coalesce.merge");
        let then_label = ctx.block_label(then_idx);
        let merge_label = ctx.block_label(merge_idx);

        ctx.block().cond_br(&is_nullish, &then_label, &merge_label);

        ctx.current_block = then_idx;
        ctx.discard_this_expr = value_discarded;
        let r = lower_expr(ctx, right)?;
        let r_block_label = ctx.block().label.clone();
        if !ctx.block().is_terminated() {
            ctx.block().br(&merge_label);
        }

        ctx.current_block = merge_idx;
        return Ok(ctx
            .block()
            .phi(DOUBLE, &[(&l, &l_block_label), (&r, &r_block_label)]));
    }

    // Lower left in the current block.
    let (l, l_bool) = lower_expr_with_truthy(ctx, left)?;
    // Capture the post-left block — left's lowering may have created new
    // blocks via nested control flow.
    let l_block_label = ctx.block().label.clone();
    let then_idx = ctx.new_block("logical.then");
    let merge_idx = ctx.new_block("logical.merge");
    let then_label = ctx.block_label(then_idx);
    let merge_label = ctx.block_label(merge_idx);

    match op {
        LogicalOp::And => {
            // a && b: if a true, evaluate b; otherwise short-circuit to merge
            ctx.block().cond_br(&l_bool, &then_label, &merge_label);
        }
        LogicalOp::Or => {
            // a || b: if a true, short-circuit to merge; otherwise evaluate b
            ctx.block().cond_br(&l_bool, &merge_label, &then_label);
        }
        LogicalOp::Coalesce => unreachable!("guarded above"),
    }

    // The "then" block evaluates the right side. When an enclosing condition
    // requested native truthiness, preserve the right operand's truthiness as
    // well as its actual JavaScript value; `&&` / `||` return an operand, so
    // replacing the value itself with a Boolean would be observably wrong.
    ctx.current_block = then_idx;
    let (r, r_bool) = if ctx.truthy_call_result_requested {
        let (value, truthy) = lower_expr_with_truthy(ctx, right)?;
        (value, Some(truthy))
    } else {
        ctx.discard_this_expr = value_discarded;
        (lower_expr(ctx, right)?, None)
    };
    let r_block_label = ctx.block().label.clone();
    if !ctx.block().is_terminated() {
        ctx.block().br(&merge_label);
    }

    // Merge block: phi between l (short-circuit path) and r (normal path).
    ctx.current_block = merge_idx;
    let result = ctx
        .block()
        .phi(DOUBLE, &[(&l, &l_block_label), (&r, &r_block_label)]);
    if let Some(r_bool) = r_bool {
        let short_circuit_truthy = match op {
            LogicalOp::And => "false",
            LogicalOp::Or => "true",
            LogicalOp::Coalesce => unreachable!("guarded above"),
        };
        let truthy = ctx.block().phi(
            crate::types::I1,
            &[
                (short_circuit_truthy, &l_block_label),
                (&r_bool, &r_block_label),
            ],
        );
        ctx.pending_truthy_call_result = Some((result.clone(), truthy));
    }
    Ok(result)
}
