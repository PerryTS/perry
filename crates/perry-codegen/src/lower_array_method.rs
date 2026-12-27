//! Array method lowering for array-typed receivers.
//!
//! Contains `lower_array_method` which dispatches `.pop()`, `.join()`,
//! `.some()`, `.every()`, `.toString()`, `.concat()`, `.sort()`,
//! `.reverse()`, `.flat()`, `.flatMap()`, plus safety-net handlers for
//! methods that normally arrive as HIR variants but may reach here as
//! generic MethodCall when the HIR lowering doesn't recognize the pattern.
//!
//! # Layer 1 migrated module (#7615, slice 1)
//!
//! Two rules, both checkable, and this module is the campaign's second one to
//! satisfy both (`expr/url_main.rs` was the template, #7617):
//!
//! 1. **Nothing in here names `expr::temp_root`.** The raw push/get/set/
//!    truncate API is the escape hatch, and every bug in the #7341 family was
//!    an ordering mistake against it. `crate::rooting::migration_ledger` fails
//!    the build if this module reaches back into it.
//! 2. **No operand register can cross a collection point**, because no arm
//!    lowers an operand. [`lowered_arg_count`] states, in one place, exactly
//!    which arguments each arm consumes; `lower_array_method` hands that list
//!    to [`crate::rooting::with_operands_rooted`], which lowers them left to
//!    right with each already-evaluated one rooted across the ones that follow,
//!    re-reads them below the last collection point, and owns the release on
//!    every path out including `?`. The arms then only *emit*. `lower_expr`
//!    does not appear in this file, which is what makes the property structural
//!    rather than per-author.
//!
//! ## What the migration found
//!
//! This module had **zero** rooting before it (the campaign map counts 37 raw
//! sites and 40 hazard sites, its highest density), and one hazard was
//! structural rather than incidental: `lower_array_method` lowered the
//! **receiver first, before the `match`**, so every arm held a NaN-boxed array
//! pointer in an SSA register across the lowering of its own arguments. For
//! any argument that can run user code — a callback literal (`js_closure_new`
//! allocates), a call, a property read with a getter — that is #7453's window
//! in the single most-travelled family of lowerings in the language:
//! `arr.map(cb)`, `arr.filter(cb)`, `arr.sort(cmp)`, `arr.concat(f())`,
//! `arr.splice(i, n, mk())`. The receiver's *slot* is a root and evacuation
//! rewrites it; the register loaded before the callback was built is not, and
//! is not re-read. That is #7114's property (3) exactly.
//!
//! It costs nothing where there is no window: `operand_protection` reuses the
//! register whenever nothing between an operand and its consumer can collect,
//! so `arr.slice(1, 2)`, `arr.includes(x)`, `arr.join(",")` and every no-arg
//! method emit byte-identical IR.
//!
use anyhow::{bail, Result};
use perry_hir::Expr;

use crate::expr::{
    emit_root_nanbox_store_on_block, lower_js_args_array, nanbox_pointer_inline,
    nanbox_string_result, unbox_to_i64, FnCtx,
};
use crate::nanbox::{double_literal, TAG_UNDEFINED};
use crate::rooting;
use crate::types::{DOUBLE, I32, I64, PTR};

/// Write the (possibly reallocated) array head produced by a growing mutator
/// (`unshift`, …) back to whichever storage backs a single-local receiver:
/// boxed cell, closure capture, plain local slot, or module global.
///
/// This is the same routing `Expr::ArrayPush` performs (see
/// `expr/array_push.rs`). Growth installs a forwarding stub at the old header,
/// but a boxed async/closure local is read through its box cell and never
/// observes that forwarding, so without this write-back a growing `unshift`
/// inside an async fn left the variable reading `undefined` (#6229).
fn emit_grow_mutator_writeback(ctx: &mut FnCtx<'_>, array_id: u32, new_box: &str) -> Result<()> {
    if crate::scope_env::access::write_back_boxed_local(ctx, array_id, new_box)? {
        return Ok(());
    }
    if let Some(&capture_idx) = ctx.closure_captures.get(&array_id) {
        let closure_ptr = crate::expr::current_closure_ptr_value(ctx, "unshift capture")?;
        let idx_str = capture_idx.to_string();
        let new_bits = ctx.block().bitcast_double_to_i64(new_box);
        ctx.block().call_void(
            "js_closure_set_capture_bits",
            &[(I64, &closure_ptr), (I32, &idx_str), (I64, &new_bits)],
        );
        // The runtime capture setter owns the precise slot barrier.
    } else if let Some(slot) = ctx.locals.get(&array_id).cloned() {
        ctx.block().store(DOUBLE, new_box, &slot);
    } else if let Some(global_name) = ctx.module_globals.get(&array_id).cloned() {
        let g_ref = format!("@{}", global_name);
        emit_root_nanbox_store_on_block(ctx.block(), new_box, &g_ref);
    }
    // Non-local receiver (property chain): rely on in-place mutation /
    // forwarding, matching the prior behavior.
    Ok(())
}

/// Emit `callee(receiver, rest..)` for `fill` and write the head it returns back
/// to a single-local receiver, but only when the binding still holds the array
/// the call operated on.
///
/// `fill` over a pre-sized array past its backing store grows the store
/// (`array/concat_reverse.rs::fill_slots`), which replaces the head, so the head
/// the call returns is written back like any growing mutator's. Two things can
/// rebind the receiver's variable before that write-back, and in both the call
/// filled the OLD array while the binding must keep the new one
/// (`a.fill(7, { valueOf() { a = [9]; return 0 } })`):
///
///  * an argument expression (`a.fill((a = [9], 0))`), which ran before the call;
///  * the call itself, whose start/end coercion runs user `valueOf` /
///    `Symbol.toPrimitive`.
///
/// So the decision is taken after the call, from two re-reads of roots: the
/// receiver, held in a temp-root slot across the call, and the binding. A
/// collection during the call rewrites both alike; a grown array leaves a
/// forwarding stub at the old head that both keep holding until the write-back,
/// so equal bits mean the binding was left alone. Nothing unrooted is held
/// across the call.
fn emit_fill_with_writeback(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    recv_box: &str,
    callee: &str,
    rest: &[(crate::types::LlvmType, &str)],
) -> Result<String> {
    emit_mutator_with_writeback(ctx, object, recv_box, |ctx| {
        let blk = ctx.block();
        let recv_handle = unbox_to_i64(blk, recv_box);
        let mut call_args = vec![(I64, recv_handle.as_str())];
        call_args.extend_from_slice(rest);
        let result = blk.call(I64, callee, &call_args);
        nanbox_pointer_inline(blk, &result)
    })
}

/// [`emit_fill_with_writeback`] for any mutator `call` that returns the
/// receiver's (possibly new) head, boxed: `push` and the mutators below.
pub(crate) fn emit_mutator_with_writeback(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    recv_box: &str,
    call: impl FnOnce(&mut FnCtx<'_>) -> String,
) -> Result<String> {
    let Expr::LocalGet(array_id) = object else {
        // Non-local receiver (property chain): nothing to write back.
        return Ok(call(ctx));
    };
    if crate::expr::ta_resolve::is_resolved(ctx, *array_id) {
        // A typed array that keeps its storage: the call returns the receiver.
        return Ok(call(ctx));
    }
    rooting::with_rooted_group(ctx, 1, |ctx, group| {
        let receiver = group.adopt_emitted(ctx, rooting::Repr::Boxed, recv_box, true);
        let new_box = call(ctx);
        let current = crate::expr::lower_expr(ctx, object)?;
        let original = group.reread_emitted(ctx, receiver);
        let blk = ctx.block();
        let current_bits = blk.bitcast_double_to_i64(&current);
        let original_bits = blk.bitcast_double_to_i64(&original);
        let unchanged = blk.icmp_eq(I64, &current_bits, &original_bits);
        let write_idx = ctx.new_block("fill.writeback");
        let done_idx = ctx.new_block("fill.writeback_done");
        let write_label = ctx.block_label(write_idx);
        let done_label = ctx.block_label(done_idx);
        ctx.block().cond_br(&unchanged, &write_label, &done_label);
        ctx.current_block = write_idx;
        emit_grow_mutator_writeback(ctx, *array_id, &new_box)?;
        ctx.block().br(&done_label);
        ctx.current_block = done_idx;
        Ok(new_box)
    })
}

/// The length of the array head `array_box`, the value `push` and `unshift`
/// return.
pub(crate) fn emit_new_length(ctx: &mut FnCtx<'_>, array_box: &str) -> String {
    let handle = unbox_to_i64(ctx.block(), array_box);
    let len = crate::expr::array_length::emit_array_length_i32(ctx, &handle);
    ctx.block().uitofp(I32, &len, DOUBLE)
}

/// `recv.push(..args)` with a spread, where the facts prove the member the
/// realm's `Array.prototype.push` (R3): the arguments become one list
/// (13.3.8.1), then one call pushes it. A lone spread needs no list: the call
/// iterates the operand itself. `None`: any other call.
pub(crate) fn try_lower_proven_spread_push(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[perry_hir::CallArg],
) -> Result<Option<String>> {
    use perry_hir::folded_call::{named_callee, Site, SITE_ARRAY_MEMBER};
    let Expr::PropertyGet {
        object,
        property,
        byte_offset,
        ..
    } = callee
    else {
        return Ok(None);
    };
    if ctx.wpfacts_off
        || property != "push"
        || !named_callee(callee)
        || !ctx
            .wpfacts
            .method_sites
            .get(&(Site::Callee(*byte_offset), property.clone()))
            .is_some_and(|flags| flags & SITE_ARRAY_MEMBER != 0)
    {
        return Ok(None);
    }
    rooting::with_rooted_group(ctx, 2, |ctx, group| {
        let recv = group.lower(ctx, object, true)?;
        if let [perry_hir::CallArg::Spread(source)] = args {
            if crate::expr::call_spread::spread_takes_the_drain(ctx, source) {
                let source = group.lower(ctx, source, false)?;
                let source_box = group.reread(ctx, source)?;
                let recv_box = group.reread(ctx, recv)?;
                let new_box = emit_fill_with_writeback(
                    ctx,
                    object,
                    &recv_box,
                    "js_array_push_spread",
                    &[(DOUBLE, &source_box)],
                )?;
                return Ok(Some(emit_new_length(ctx, &new_box)));
            }
        }
        crate::expr::call_spread::bundle_args_rooted(ctx, args, false, |ctx, list| {
            let recv_box = group.reread(ctx, recv)?;
            let new_box = emit_fill_with_writeback(
                ctx,
                object,
                &recv_box,
                "js_array_push_list",
                &[(I64, list)],
            )?;
            Ok(Some(emit_new_length(ctx, &new_box)))
        })
    })
}

/// How many **leading** arguments the arm for `property` lowers, in source
/// order. The module's operand contract, stated once.
///
/// `lower_array_method` lowers the receiver plus exactly these arguments
/// through [`rooting::with_operands_rooted`] and hands the arms the re-read
/// values; no arm lowers anything itself. Registering a new method here is
/// therefore how it gets rooted, and forgetting to is not a silent hazard — see
/// the asymmetry below.
///
/// **Under-counting is loud, over-counting is benign.** An arm that indexes a
/// value the table did not produce panics during codegen, immediately and on
/// the first program that reaches it. An arm handed a value it ignores costs an
/// evaluation the arm would otherwise skip — which JS requires anyway (every
/// argument is evaluated), so the failure mode is a spec *fix*, not a
/// miscompile.
fn lowered_arg_count(property: &str, args: &[Expr]) -> usize {
    let declared = match property {
        // Receiver-only. `arr.reverse()` ignores its arguments entirely today;
        // lowering them here would be a behaviour change (an added evaluation),
        // not a rooting fix.
        "reverse" => 0,
        // One: separator, depth, callback, comparator or index.
        "join" | "flat" | "sort" | "at" => 1,
        // Two: callback + thisArg, value + fromIndex, start + end, source +
        // offset, index + value.
        "some" | "every" | "find" | "findIndex" | "findLast" | "findLastIndex" | "map"
        | "filter" | "forEach" | "flatMap" | "reduce" | "reduceRight" | "includes" | "indexOf"
        | "lastIndexOf" | "slice" | "set" | "subarray" => 2,
        // `arr.with(i, v)` only claims its two arguments when the guarded arm
        // below actually fires; otherwise it falls through to the catch-all,
        // which is variadic.
        "with" if args.len() >= 2 => 2,
        // Three: `fill(value, start, end)`, `copyWithin(target, start, end)`.
        "fill" | "copyWithin" => 3,
        // Variadic — `concat`, `unshift`, `splice`, the dynamic-dispatch arms
        // and the catch-all — plus the no-arg methods that still evaluate
        // their extras for side effects (`pop`, `shift`, `entries`, `keys`,
        // `values`).
        _ => args.len(),
    };
    declared.min(args.len())
}

/// Argument `i`'s re-read value, or `undefined` when the call site omitted it.
///
/// Every arm that can be called with the argument missing pads it with
/// `undefined` rather than failing to compile, so the runtime raises the
/// spec's TypeError instead (#4091, and the `includes`/`indexOf`/`at` arms
/// which have a defined meaning for `undefined`). That was eighteen copies of
/// the same three lines.
fn arg_or_undefined(arg_vals: &[String], i: usize) -> String {
    arg_vals
        .get(i)
        .cloned()
        .unwrap_or_else(|| double_literal(f64::from_bits(TAG_UNDEFINED)))
}

/// The receiver followed by the arguments [`lowered_arg_count`] claims, which
/// is the list `lower_array_method` roots as a group.
fn operand_exprs<'a>(object: &'a Expr, property: &str, args: &'a [Expr]) -> Vec<&'a Expr> {
    std::iter::once(object)
        .chain(args.iter().take(lowered_arg_count(property, args)))
        .collect()
}

/// Lower `arr.method(args…)` for an array-typed receiver. Currently
/// supported: `pop`, `join`. `push` is handled separately by the HIR
/// `Expr::ArrayPush` variant (Phase B.7).
pub(crate) fn lower_array_method(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    args: &[Expr],
) -> Result<String> {
    lower_array_arms(ctx, object, property, args, None, false)
}

/// Whether [`lower_array_member`] runs `property` with `argc` arguments as a
/// direct runtime call that evaluates every argument: the arms below, each
/// at the arities it lowers without the by-name dispatcher. A surplus
/// argument an arm would not evaluate is no direct form.
pub(crate) fn has_direct_form(property: &str, argc: usize) -> bool {
    match property {
        "pop" | "shift" | "entries" | "keys" | "values" | "concat" => true,
        "reverse" => argc == 0,
        "join" | "flat" | "sort" | "at" | "toReversed" | "toSorted" => argc <= 1,
        // With a `thisArg` the arm needs the static type.
        "some" | "every" | "find" | "findIndex" | "findLast" | "findLastIndex" | "map"
        | "filter" | "forEach" | "flatMap" => argc <= 1,
        "reduce" | "reduceRight" | "includes" | "indexOf" | "lastIndexOf" | "slice" => argc <= 2,
        "with" => argc == 2,
        "fill" | "copyWithin" => (1..=3).contains(&argc),
        "push" | "toSpliced" | "unshift" | "splice" => true,
        _ => false,
    }
}

/// The call of a member the facts prove the realm's `Array.prototype`
/// built-in, with the receiver's `nullish` test, if it has one, before the
/// arguments (`lower_call::member_call`).
pub(crate) fn lower_array_member(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    args: &[Expr],
    nullish: crate::lower_call::member_call::NullishEdge,
) -> Result<String> {
    lower_array_arms(ctx, object, property, args, nullish, true)
}

/// The arms. `proven`: the member is the built-in. A static Array type alone
/// says nothing about an own `push` or a relinked prototype, so the `push`
/// arms need the proof; without it the call is by name.
fn lower_array_arms(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    args: &[Expr],
    nullish: crate::lower_call::member_call::NullishEdge,
    proven: bool,
) -> Result<String> {
    // The receiver and every argument this arm consumes, lowered left to right
    // with each already-evaluated value rooted across the ones that follow and
    // re-read below the last of them. Before the migration the receiver was
    // lowered above the `match` and held in a register across every argument
    // lowering — #7453's window, in every arm at once.
    let operands = operand_exprs(object, property, args);
    use crate::lower_call::member_call::with_receiver_tested;
    with_receiver_tested(ctx, property, nullish, &operands, |ctx, vals| {
        let recv_box = &vals[0];
        let arg_vals = &vals[1..];

        match property {
            "pop" => {
                // No-arg method; JS ignores extras but evaluates them for side
                // effects before the call — which is why they are in the rooted
                // operand list even though their values are discarded: they are
                // collection points the receiver has to cross.
                //
                // Inline plain-array tier with `js_array_pop_f64` behind it
                // (`expr/array_pop.rs`). Returns the popped element boxed
                // (`undefined` when empty, from the call).
                Ok(crate::expr::array_pop::lower_array_pop_inline(
                    ctx, recv_box,
                ))
            }
            "join" => {
                let sep_box = arg_or_undefined(arg_vals, 0);
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                let result_handle = blk.call(
                    I64,
                    "js_array_join_value",
                    &[(I64, &recv_handle), (DOUBLE, &sep_box)],
                );
                Ok(nanbox_string_result(blk, &result_handle))
            }
            "some" | "every" => {
                // An explicit `thisArg` (2nd argument) must bind the callback's
                // `this`; the dense helpers don't take one (they bind undefined),
                // so [`this_arg_call`] calls the receiver's method with it.
                if args.len() >= 2 {
                    let gen_fn = if property == "some" {
                        "js_arraylike_some"
                    } else {
                        "js_arraylike_every"
                    };
                    return this_arg_call(ctx, object, recv_box, property, arg_vals, gen_fn);
                }

                // `arr.some()` / `arr.every()` with no callback must throw a
                // runtime TypeError ("undefined is not a function"), not fail to
                // compile — pad a missing callback with `undefined` and let
                // `js_validate_array_callback` raise it. (A trailing `thisArg`
                // is accepted but not yet applied.)
                let cb_box = arg_or_undefined(arg_vals, 0);
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // #4091: throw TypeError for a non-callable callback before iterating.
                let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
                let runtime_fn = if property == "some" {
                    "js_array_some"
                } else {
                    "js_array_every"
                };
                Ok(blk.call(
                    DOUBLE,
                    runtime_fn,
                    &[(I64, &recv_handle), (I64, &cb_handle)],
                ))
            }
            "toString" => {
                // A source-level method call must resolve the current property:
                // `Array.prototype.toString` is writable, and replacing it with
                // `Object.prototype.toString` must affect even statically-known
                // arrays. The runtime dispatcher preserves own-property
                // precedence and invokes the live prototype method.
                emit_native_method_dispatch(ctx, recv_box, property, arg_vals)
            }
            "concat" => {
                // #2805: arr.concat(...args) — spec-complete, non-mutating, variadic.
                // Issue #637: pre-fix this called `js_array_concat` (mutating
                // — used internally by spread-into-array desugar) which wrote
                // `other`'s elements into `recv`'s storage. When `recv` was the
                // result of `Object.keys(privateField)` (which fast-paths to
                // returning `(*obj).keys_array` directly — see
                // `js_object_keys`), the user-visible `k.concat(k2)` call
                // mutated the source object's keys_array, corrupting Object.keys
                // output for that object thereafter and aliasing it with newly-
                // allocated keys_arrays of OTHER objects via GC reuse. The
                // user-visible `.concat()` is spec-non-mutating; route to the
                // dedicated non-mutating helper.
                //
                // Every argument lands in an alloca buffer of raw NaN-boxed
                // doubles, then `js_array_concat_variadic(recv, ptr, count)`
                // applies Symbol.isConcatSpreadable / array-like spreading and
                // always returns a fresh array (receiver unchanged). Mirrors
                // the `unshift` variadic pattern below.
                //
                // The buffer stores are pure, so the group's re-read above them
                // is the last thing that has to happen below a collection point.
                let recv_handle = unbox_to_i64(ctx.block(), recv_box);
                // No args: a null buffer + 0 count (concat() returns a copy).
                // #10463: otherwise an entry-block buffer — allocated in the
                // current block it grew the stack on every loop iteration.
                let (buf_reg, count_str) = lower_js_args_array(ctx, &arg_vals);
                let blk = ctx.block();
                let result = blk.call(
                    I64,
                    "js_array_concat_variadic",
                    &[(I64, &recv_handle), (PTR, &buf_reg), (I32, &count_str)],
                );
                Ok(nanbox_pointer_inline(blk, &result))
            }
            "sort" => {
                // arr.sort() — default comparator (stringwise compare).
                // arr.sort(cb) — custom comparator path.
                //
                // Pre-migration this unboxed the receiver ABOVE the `if`, then
                // lowered the comparator, then unboxed the receiver a SECOND
                // time — so the comparator path emitted a dead unbox and the
                // live one was still derived from a register that predated the
                // comparator's lowering. Both unboxes now sit below the rooted
                // re-read, one per path.
                let result = if args.is_empty() {
                    let blk = ctx.block();
                    let recv_handle = unbox_to_i64(blk, recv_box);
                    blk.call(I64, "js_array_sort_default", &[(I64, &recv_handle)])
                } else {
                    let blk = ctx.block();
                    let recv_handle = unbox_to_i64(blk, recv_box);
                    // #2796: validate comparator (function | undefined) before sorting.
                    let cb_handle = blk.call(
                        I64,
                        "js_validate_array_comparator",
                        &[(DOUBLE, &arg_vals[0])],
                    );
                    blk.call(
                        I64,
                        "js_array_sort_with_comparator",
                        &[(I64, &recv_handle), (I64, &cb_handle)],
                    )
                };
                Ok(nanbox_pointer_inline(ctx.block(), &result))
            }
            "reverse" => {
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                let result = blk.call(I64, "js_array_reverse", &[(I64, &recv_handle)]);
                Ok(nanbox_pointer_inline(blk, &result))
            }
            "copyWithin" => {
                // ECMA-262 §23.1.3.5 `arr.copyWithin(target, start?, end?)`.
                // The HIR `Expr::ArrayCopyWithin` lowering in `expr_call.rs:3461`
                // only fires when the receiver is a local — literal-receiver
                // calls (`[1,2,3,4,5].copyWithin(0, 1)`) fall through to here.
                // Without this arm the call returned the receiver unchanged,
                // because the general method-dispatch fallback doesn't know
                // about copyWithin and silently no-op'd.
                if args.is_empty() {
                    bail!("perry-codegen: Array.copyWithin expects 1-3 args, got 0",);
                }
                Ok(emit_array_method_on_values(
                    ctx, property, recv_box, arg_vals,
                ))
            }
            // An explicit `thisArg` binds the mapper's `this`; the dense helper
            // takes none, so [`this_arg_call`] calls the receiver's method.
            "flatMap" if args.len() >= 2 => this_arg_call(
                ctx,
                object,
                recv_box,
                property,
                arg_vals,
                "js_arraylike_flatMap",
            ),
            "flat" | "flatMap" => Ok(emit_array_method_on_values(
                ctx, property, recv_box, arg_vals,
            )),
            // -------- Safety-net handlers for methods that normally arrive --------
            // as HIR variants but may reach here as generic MethodCall when
            // the HIR lowering doesn't recognize the pattern.
            "find" => {
                // An explicit `thisArg` (2nd argument) must bind the callback's
                // `this`; the dense helpers don't take one (they bind undefined),
                // so [`this_arg_call`] calls the receiver's method with it.
                if args.len() >= 2 {
                    return this_arg_call(
                        ctx,
                        object,
                        recv_box,
                        property,
                        arg_vals,
                        "js_arraylike_find",
                    );
                }

                // 0-arg → runtime TypeError (pad undefined), not compile-fail.
                let cb_box = arg_or_undefined(arg_vals, 0);
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // #4091: throw TypeError for a non-callable callback before iterating.
                let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
                Ok(blk.call(
                    DOUBLE,
                    "js_array_find",
                    &[(I64, &recv_handle), (I64, &cb_handle)],
                ))
            }
            "findIndex" => {
                // An explicit `thisArg` (2nd argument) must bind the callback's
                // `this`; the dense helpers don't take one (they bind undefined),
                // so [`this_arg_call`] calls the receiver's method with it.
                if args.len() >= 2 {
                    return this_arg_call(
                        ctx,
                        object,
                        recv_box,
                        property,
                        arg_vals,
                        "js_arraylike_findIndex",
                    );
                }

                // 0-arg → runtime TypeError (pad undefined), not compile-fail.
                let cb_box = arg_or_undefined(arg_vals, 0);
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // #4091: throw TypeError for a non-callable callback before iterating.
                let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
                let i32_v = blk.call(
                    I32,
                    "js_array_findIndex",
                    &[(I64, &recv_handle), (I64, &cb_handle)],
                );
                Ok(blk.sitofp(I32, &i32_v, DOUBLE))
            }
            "findLast" => {
                // An explicit `thisArg` binds the predicate's `this`, as for `find`.
                if args.len() >= 2 {
                    return this_arg_call(
                        ctx,
                        object,
                        recv_box,
                        property,
                        arg_vals,
                        "js_arraylike_findLast",
                    );
                }
                // 0-arg → runtime TypeError (pad undefined), not compile-fail.
                let cb_box = arg_or_undefined(arg_vals, 0);
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // #4091: throw TypeError for a non-callable callback before iterating.
                let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
                Ok(blk.call(
                    DOUBLE,
                    "js_array_find_last",
                    &[(I64, &recv_handle), (I64, &cb_handle)],
                ))
            }
            "findLastIndex" => {
                // An explicit `thisArg` binds the predicate's `this`, as for `find`.
                if args.len() >= 2 {
                    return this_arg_call(
                        ctx,
                        object,
                        recv_box,
                        property,
                        arg_vals,
                        "js_arraylike_findLastIndex",
                    );
                }
                // 0-arg → runtime TypeError (pad undefined), not compile-fail.
                let cb_box = arg_or_undefined(arg_vals, 0);
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // #4091: throw TypeError for a non-callable callback before iterating.
                let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
                let i32_v = blk.call(
                    I32,
                    "js_array_find_last_index",
                    &[(I64, &recv_handle), (I64, &cb_handle)],
                );
                Ok(blk.sitofp(I32, &i32_v, DOUBLE))
            }
            "reduce" => {
                if args.len() > 2 {
                    bail!(
                        "perry-codegen: Array.reduce expects 1-2 args, got {}",
                        args.len()
                    );
                }
                // 0-arg → runtime TypeError (callback validation on undefined),
                // not compile-fail.
                let cb_box = arg_or_undefined(arg_vals, 0);
                let (has_initial, initial_box) = if args.len() == 2 {
                    (1i32, arg_vals[1].clone())
                } else {
                    (0i32, "0.0".to_string())
                };
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // #4091: throw TypeError for a non-callable callback before iterating.
                let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
                let has_init_str = format!("{}", has_initial);
                Ok(blk.call(
                    DOUBLE,
                    "js_array_reduce",
                    &[
                        (I64, &recv_handle),
                        (I64, &cb_handle),
                        (I32, &has_init_str),
                        (DOUBLE, &initial_box),
                    ],
                ))
            }
            "reduceRight" => {
                if args.len() > 2 {
                    bail!(
                        "perry-codegen: Array.reduceRight expects 1-2 args, got {}",
                        args.len()
                    );
                }
                Ok(emit_array_method_on_values(
                    ctx, property, recv_box, arg_vals,
                ))
            }
            "map" => {
                // An explicit `thisArg` (2nd argument) must bind the callback's
                // `this`; the dense helpers don't take one (they bind undefined),
                // so [`this_arg_call`] calls the receiver's method with it.
                if args.len() >= 2 {
                    return this_arg_call(
                        ctx,
                        object,
                        recv_box,
                        property,
                        arg_vals,
                        "js_arraylike_map",
                    );
                }

                // 0-arg → runtime TypeError (pad undefined), not compile-fail.
                let cb_box = arg_or_undefined(arg_vals, 0);
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // #4091: throw TypeError for a non-callable callback before iterating.
                // `map` uses a receiver-aware validator (TypedArray.map renders its
                // non-callable message differently than Array.prototype.map).
                let cb_handle = blk.call(
                    I64,
                    "js_validate_array_map_callback",
                    &[(I64, &recv_handle), (DOUBLE, &cb_box)],
                );
                let result = blk.call(
                    I64,
                    "js_array_map",
                    &[(I64, &recv_handle), (I64, &cb_handle)],
                );
                Ok(nanbox_pointer_inline(blk, &result))
            }
            "filter" => {
                // An explicit `thisArg` (2nd argument) must bind the callback's
                // `this`; the dense helpers don't take one (they bind undefined),
                // so [`this_arg_call`] calls the receiver's method with it.
                if args.len() >= 2 {
                    return this_arg_call(
                        ctx,
                        object,
                        recv_box,
                        property,
                        arg_vals,
                        "js_arraylike_filter",
                    );
                }

                // 0-arg → runtime TypeError (pad undefined), not compile-fail.
                let cb_box = arg_or_undefined(arg_vals, 0);
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // #4091: throw TypeError for a non-callable callback before iterating.
                let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
                let result = blk.call(
                    I64,
                    "js_array_filter",
                    &[(I64, &recv_handle), (I64, &cb_handle)],
                );
                Ok(nanbox_pointer_inline(blk, &result))
            }
            "forEach" => {
                // An explicit `thisArg` (2nd argument) must bind the callback's
                // `this`; the dense helpers don't take one (they bind undefined),
                // so [`this_arg_call`] calls the receiver's method with it.
                if args.len() >= 2 {
                    return this_arg_call(
                        ctx,
                        object,
                        recv_box,
                        property,
                        arg_vals,
                        "js_arraylike_forEach",
                    );
                }

                // 0-arg → runtime TypeError (pad undefined), not compile-fail.
                let cb_box = arg_or_undefined(arg_vals, 0);
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // #4091: throw TypeError for a non-callable callback before iterating.
                let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
                blk.call_void(
                    "js_array_forEach",
                    &[(I64, &recv_handle), (I64, &cb_handle)],
                );
                // forEach returns undefined
                Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
            }
            "includes" => {
                if args.len() > 2 {
                    bail!(
                        "perry-codegen: Array.includes expects 1-2 args, got {}",
                        args.len()
                    );
                }
                // 0-arg → includes(undefined), not compile-fail.
                let val_box = arg_or_undefined(arg_vals, 0);
                // #2804: optional fromIndex (2nd arg). has_from=1 + lowered index
                // when present; otherwise has_from=0 with a placeholder DOUBLE.
                let (from_box, has_from) = if args.len() == 2 {
                    (arg_vals[1].clone(), "1")
                } else {
                    (val_box.clone(), "0")
                };
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // Use `js_array_includes_jsvalue` for deep equality so
                // string values stored in arrays (from e.g. `Object.keys()`
                // or `Object.getOwnPropertyNames()`) match by content, not
                // pointer identity. The `*_f64` variant compares raw bits
                // which fails for strings allocated at different sites.
                let i32_v = blk.call(
                    I32,
                    "js_array_includes_jsvalue",
                    &[
                        (I64, &recv_handle),
                        (DOUBLE, &val_box),
                        (DOUBLE, &from_box),
                        (I32, has_from),
                    ],
                );
                // Convert i32 boolean to NaN-boxed true/false
                let bit = blk.icmp_ne(I32, &i32_v, "0");
                let tagged = blk.select(
                    "i1",
                    &bit,
                    I64,
                    crate::nanbox::TAG_TRUE_I64,
                    crate::nanbox::TAG_FALSE_I64,
                );
                Ok(blk.bitcast_i64_to_double(&tagged))
            }
            "indexOf" => {
                if args.len() > 2 {
                    bail!(
                        "perry-codegen: Array.indexOf expects 1-2 args, got {}",
                        args.len()
                    );
                }
                // 0-arg → search for `undefined` from index 0, not compile-fail.
                let val_box = arg_or_undefined(arg_vals, 0);
                // #2804: optional fromIndex (2nd arg). has_from=1 + lowered index
                // when present; otherwise has_from=0 with a placeholder DOUBLE.
                let (from_box, has_from) = if args.len() == 2 {
                    (arg_vals[1].clone(), "1")
                } else {
                    (val_box.clone(), "0")
                };
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                // Issue #214: route through `_jsvalue` so string elements
                // match by content (handles SSO + heap-string mixed arrays
                // — `arr.indexOf("hello")` on a `JSON.parse(...)`-derived
                // string array returned -1 because the SSO element bits
                // never bit-equal the heap-string needle bits). Mirrors
                // the existing `includes` arm.
                let i64_v = blk.call(
                    I64,
                    "js_array_indexOf_jsvalue",
                    &[
                        (I64, &recv_handle),
                        (DOUBLE, &val_box),
                        (DOUBLE, &from_box),
                        (I32, has_from),
                    ],
                );
                Ok(blk.sitofp(I64, &i64_v, DOUBLE))
            }
            "lastIndexOf" => {
                if args.len() > 2 {
                    bail!(
                        "perry-codegen: Array.lastIndexOf expects 1-2 args, got {}",
                        args.len()
                    );
                }
                // 0-arg → search for `undefined`, not compile-fail.
                let val_box = arg_or_undefined(arg_vals, 0);
                // Optional fromIndex: with has_from=1 pass the lowered index;
                // when absent pass has_from=0 (runtime defaults to length-1) and
                // reuse `val_box` as an ignored placeholder DOUBLE operand.
                let (from_box, has_from) = if args.len() == 2 {
                    (arg_vals[1].clone(), "1")
                } else {
                    (val_box.clone(), "0")
                };
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                let i64_v = blk.call(
                    I64,
                    "js_array_last_index_of_jsvalue",
                    &[
                        (I64, &recv_handle),
                        (DOUBLE, &val_box),
                        (DOUBLE, &from_box),
                        (I32, has_from),
                    ],
                );
                Ok(blk.sitofp(I64, &i64_v, DOUBLE))
            }
            "at" => {
                // `arr.at()` with no index → `at(undefined)` → index 0, not a
                // compile error.
                let idx_box = arg_or_undefined(arg_vals, 0);
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                Ok(blk.call(
                    DOUBLE,
                    "js_array_at",
                    &[(I64, &recv_handle), (DOUBLE, &idx_box)],
                ))
            }
            "slice" => {
                if args.len() > 2 {
                    bail!(
                        "perry-codegen: Array.slice expects 0-2 args, got {}",
                        args.len()
                    );
                }
                let start_value = if args.is_empty() {
                    "0.0".to_string()
                } else {
                    arg_vals[0].clone()
                };
                let end_value = if args.len() == 2 {
                    arg_vals[1].clone()
                } else {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                };
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                let result = blk.call(
                    I64,
                    "js_array_slice_values",
                    &[
                        (I64, &recv_handle),
                        (DOUBLE, &start_value),
                        (DOUBLE, &end_value),
                    ],
                );
                Ok(nanbox_pointer_inline(blk, &result))
            }
            "shift" => {
                // No-arg method; extras are evaluated for side effects then
                // ignored — see the `pop` arm for why they are still operands.
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                Ok(blk.call(DOUBLE, "js_array_shift_f64", &[(I64, &recv_handle)]))
            }
            "fill" => {
                // ECMA-262 Array.prototype.fill(value, start?, end?). The
                // 2-/3-arg forms route through `js_array_fill_range` which
                // applies the spec's negative-index + clamp rules and fills
                // `[start, end)`. The 1-arg form keeps the existing
                // whole-array fast path.
                match args.len() {
                    // `arr.fill()` with no value fills the whole array with
                    // `undefined` (ECMA-262 step: value defaults to undefined).
                    0 | 1 => {
                        let val_box = arg_or_undefined(arg_vals, 0);
                        emit_fill_with_writeback(
                            ctx,
                            object,
                            recv_box,
                            "js_array_fill",
                            &[(DOUBLE, &val_box)],
                        )
                    }
                    2 | 3 => {
                        let end_d = if args.len() == 3 {
                            arg_vals[2].clone()
                        } else {
                            // Default end = +Infinity → clamps to length in the runtime.
                            double_literal(f64::INFINITY)
                        };
                        emit_fill_with_writeback(
                            ctx,
                            object,
                            recv_box,
                            "js_array_fill_range",
                            &[
                                (DOUBLE, &arg_vals[0]),
                                (DOUBLE, &arg_vals[1]),
                                (DOUBLE, &end_d),
                            ],
                        )
                    }
                    _ => bail!(
                        "perry-codegen: Array.fill expects 1-3 args, got {}",
                        args.len()
                    ),
                }
            }
            // R3: one call does the whole algorithm (23.1.3.23: one length
            // read, the Sets, one length Set), so `push(a, b)` is not two
            // pushes.
            "push" if proven && arg_vals.len() == 1 => {
                let new_box = emit_fill_with_writeback(
                    ctx,
                    object,
                    recv_box,
                    "js_array_push_f64_spec",
                    &[(DOUBLE, &arg_vals[0])],
                )?;
                Ok(emit_new_length(ctx, &new_box))
            }
            "push" if proven => {
                let (buf_ptr, count_str) = lower_js_args_array(ctx, &arg_vals);
                let new_box = emit_fill_with_writeback(
                    ctx,
                    object,
                    recv_box,
                    "js_array_push_variadic",
                    &[(PTR, &buf_ptr), (I32, &count_str)],
                )?;
                Ok(emit_new_length(ctx, &new_box))
            }
            "unshift" => {
                // #2814 + Issue #656: returns the new array length per ECMA-262.
                // 0 args -> no mutation per spec, but frozen/non-writable guards
                // must still fire (ECMA-262 §23.1.3.31 step 8 always calls Set
                // [[length]] even for 0-arg). Route through the variadic helper
                // with null/0 so the runtime guards run. N args -> insert all
                // items at the front in source order via the variadic helper.
                // The (possibly reallocated) array forwards from its old pointer,
                // so in-place mutation stays visible to the receiver slot.
                // #10463: an entry-block buffer (null/0 for no arguments).
                let (buf_ptr, count_str) = lower_js_args_array(ctx, &arg_vals);
                // #6229: write the (possibly reallocated) header back to the
                // receiver's storage. Growth installs a forwarding stub on the old
                // header, but a boxed async/closure local is read through its box
                // cell and never observes that forwarding, so a growing `unshift`
                // inside an async fn left the variable reading `undefined`.
                let new_box = emit_fill_with_writeback(
                    ctx,
                    object,
                    recv_box,
                    "js_array_unshift_variadic",
                    &[(PTR, &buf_ptr), (I32, &count_str)],
                )?;
                Ok(emit_new_length(ctx, &new_box))
            }
            // Issue #655 (chained-receiver path): without this arm, a
            // chained `obj.field.splice(...)` resolved through `is_array_expr`
            // (now that interface property types are recognized) but fell
            // off the end of `lower_array_method` into the silent fallback,
            // which returned the receiver unchanged and never invoked
            // `js_array_splice`. The HIR-level `Expr::ArraySplice` variant
            // covers single-identifier receivers; this arm handles the
            // generic property-chained case (`m.get(k)!.field.splice(...)`).
            // Writeback to the source storage is best-effort for the local
            // / module-global cases — when the array's parent is a heap
            // property we do not re-emit a PropertySet here, matching the
            // existing `Expr::ArraySplice` lowering's tolerance for
            // missing local IDs. In-place mutation is correct regardless;
            // only growth-induced reallocation could leave the parent
            // pointing at the old header (queue-deletion patterns never
            // grow the array, so the issue's hot path is unaffected).
            "splice" => {
                let start_d = if args.is_empty() {
                    "0.0".to_string()
                } else {
                    arg_vals[0].clone()
                };
                let count_d = if args.len() >= 2 {
                    arg_vals[1].clone()
                } else if args.is_empty() {
                    "0.0".to_string()
                } else {
                    "2147483647.0".to_string()
                };
                let item_vals: Vec<String> = arg_vals.iter().skip(2).cloned().collect();
                // #10463: the out-parameter and the item buffer are entry-block
                // allocas; `blk.alloca` here would grow the stack per iteration.
                let out_slot = ctx.func.alloca_entry(I64);
                let blk = ctx.block();
                blk.store(I64, "0", &out_slot);
                // The runtime converts both operands (clamped: `fptosi` of an
                // infinite index is poison, test262 splice/S15.4.4.12_A2.1_T3),
                // with the array, the count and the items rooted.
                let (items_ptr, items_count_str) = lower_js_args_array(ctx, &item_vals);
                let mut deleted_handle = String::new();
                // Best-effort writeback when the receiver is a single local
                // — mirrors the `Expr::ArraySplice` lowering. For
                // property-chained receivers we leave the parent pointing
                // at the original header; growth-induced reallocation is
                // a corner case that doesn't fire on queue-shrink usage.
                emit_mutator_with_writeback(ctx, object, recv_box, |ctx| {
                    let blk = ctx.block();
                    deleted_handle = blk.call(
                        I64,
                        "js_array_splice_values",
                        &[
                            (DOUBLE, recv_box),
                            (DOUBLE, &start_d),
                            (DOUBLE, &count_d),
                            (PTR, &items_ptr),
                            (I32, &items_count_str),
                            (PTR, &out_slot),
                        ],
                    );
                    let modified_handle = blk.load(I64, &out_slot);
                    nanbox_pointer_inline(blk, &modified_handle)
                })?;
                Ok(nanbox_pointer_inline(ctx.block(), &deleted_handle))
            }
            // #2384: build a real `.next()`-bearing iterator OBJECT (not an eager
            // materialized array) so manual `.next().value` matches Node; spread /
            // for-of / Array.from already drive `.next()` on the iterator class id.
            "entries" => {
                let blk = ctx.block();
                // Full bits, not the 48-bit mask: the runtime router classifies
                // non-pointer receivers (Web Streams handle ids are plain
                // doubles whose masked bits look like heap addresses).
                let recv_handle = blk.bitcast_double_to_i64(recv_box);
                let result = blk.call(I64, "js_array_entries_iter_obj", &[(I64, &recv_handle)]);
                Ok(nanbox_pointer_inline(blk, &result))
            }
            "keys" => {
                let blk = ctx.block();
                let recv_handle = blk.bitcast_double_to_i64(recv_box);
                let result = blk.call(I64, "js_array_keys_iter_obj", &[(I64, &recv_handle)]);
                Ok(nanbox_pointer_inline(blk, &result))
            }
            "values" => {
                let blk = ctx.block();
                let recv_handle = blk.bitcast_double_to_i64(recv_box);
                let result = blk.call(I64, "js_array_values_iter_obj", &[(I64, &recv_handle)]);
                Ok(nanbox_pointer_inline(blk, &result))
            }
            // Issue #515 followup: `arr.with(idx, val)` reaches here when the
            // receiver passes `is_array_expr` but the HIR fold bailed (e.g. the
            // receiver is an `any`-typed local whose initializer is an Array
            // literal — `is_array_expr` recognizes this even though the binding's
            // declared type is `Type::Any`). Without this arm the catch-all below
            // silently returned the receiver unchanged.
            "with" if args.len() >= 2 => {
                let blk = ctx.block();
                let recv_handle = unbox_to_i64(blk, recv_box);
                let result = blk.call(
                    I64,
                    "js_array_with",
                    &[
                        (I64, &recv_handle),
                        (DOUBLE, &arg_vals[0]),
                        (DOUBLE, &arg_vals[1]),
                    ],
                );
                Ok(nanbox_pointer_inline(blk, &result))
            }
            // #2384: iterator-protocol methods. A value-level `arr.entries()` /
            // `.keys()` / `.values()` now yields a real iterator OBJECT, but
            // `is_array_expr` still classifies the binding as an array (the static
            // type is `Array<…>`), so `e.next()` routes here. Returning `recv_box`
            // (the old catch-all) handed back the iterator object itself —
            // `.next().value` was then `undefined` (same class of bug as #800's
            // `lastIndexOf`). Route through the runtime's generic dispatch so the
            // `ARRAY_ITERATOR_CLASS_ID` check reaches `dispatch_array_iterator_method`.
            // #2808: `Array.prototype.toLocaleString` has no static HIR fold, so a
            // typed / `as any` array receiver reaches this codegen path. The old
            // catch-all returned the receiver unchanged (so `JSON.stringify` saw
            // the array, not the joined locale string). Route through the runtime
            // dispatch tower, which walks elements and calls each element's own
            // `toLocaleString(locales, options)`.
            "next" | "return" | "throw" | "toLocaleString" => {
                emit_native_method_dispatch(ctx, recv_box, property, arg_vals)
            }
            // #2803 / #10476: `toReversed` / `toSorted` / `toSpliced` fold to
            // `Expr::ArrayTo*` upstream only for a receiver HIR proves is an
            // Array (a method NAME is no proof). One this pass proves — e.g. an
            // `any`-annotated binding of an array literal — arrives here and
            // keeps the same direct helpers rather than paying for dispatch.
            "toReversed" | "toSorted" | "toSpliced" => Ok(emit_array_method_on_values(
                ctx, property, recv_box, arg_vals,
            )),
            // #3148: TypedArray.prototype.set(source, offset?). The runtime
            // copies when `Get(recv, "set")` is the builtin (a typed array on
            // its intrinsic chain) and otherwise calls whatever `set` the
            // receiver has, with this site's argument count: a user `set`, or
            // on a plain Array (the broadened `is_array_expr` routes those
            // here too) the missing method's TypeError.
            "set" => {
                let src_box = arg_or_undefined(arg_vals, 0);
                let off_box = if args.len() >= 2 {
                    arg_vals[1].clone()
                } else {
                    double_literal(0.0)
                };
                let argc = args.len().min(2).to_string();
                Ok(ctx.block().call(
                    DOUBLE,
                    "js_typed_array_set_call",
                    &[
                        (DOUBLE, recv_box),
                        (DOUBLE, &src_box),
                        (DOUBLE, &off_box),
                        (I32, &argc),
                    ],
                ))
            }
            // #3148: TypedArray.prototype.subarray(begin?, end?). The runtime
            // builds the view when `Get(recv, "subarray")` is the builtin (a
            // typed array on its intrinsic chain) and otherwise calls whatever
            // `subarray` the receiver has (an own one, one on a relinked
            // chain), with this site's argument count.
            "subarray" => {
                let begin_box = arg_or_undefined(arg_vals, 0);
                let end_box = arg_or_undefined(arg_vals, 1);
                let argc = args.len().min(2).to_string();
                Ok(ctx.block().call(
                    DOUBLE,
                    "js_typed_array_subarray_call",
                    &[
                        (DOUBLE, recv_box),
                        (DOUBLE, &begin_box),
                        (DOUBLE, &end_box),
                        (I32, &argc),
                    ],
                ))
            }
            // Unknown method on an (statically-typed) array receiver. This is NOT
            // a built-in array method, so it is a user-stored own property
            // (`arr.getClass = Object.prototype.toString; arr.getClass()`,
            // `arr.myFn = function(){…}; arr.myFn()`) or an inherited method. The
            // old catch-all returned `recv_box` unchanged, so any such call
            // silently evaluated to the array itself. Route through the runtime
            // dispatch tower, which checks the array's own named properties
            // (`array/named_props.rs`) for a stored callable (invoking it with
            // `this` = arr) before falling back.
            _ => emit_native_method_dispatch(ctx, recv_box, property, arg_vals),
        }
    })
}

/// Whether [`emit_array_method_on_values`] lowers `property` called with
/// `argc` arguments without a compile-time arity error.
pub(crate) fn is_array_method_on_values(property: &str, argc: usize) -> bool {
    match property {
        "flat" | "toReversed" | "toSorted" | "toSpliced" => true,
        // `js_array_flatMap` takes no `thisArg`; a second argument binds the
        // mapper's `this` (23.1.3.14), so that call keeps its method call.
        "flatMap" => argc <= 1,
        "reduceRight" => argc <= 2,
        "copyWithin" => argc >= 1,
        _ => false,
    }
}

/// The dense-Array lowering of the ES2019+ flatten, right-fold and copy
/// methods on an already-evaluated receiver and arguments — the runtime calls
/// the `Expr::Array*` folds make. Shared by the arms above and by the
/// plain-array arm of the receiver-kind guard (#10476). The receiver may be
/// a typed array or Buffer here too; each helper re-dispatches on that before
/// reading an ArrayHeader. Surplus arguments were evaluated and are ignored.
///
/// Only names [`is_array_method_on_values`] accepts reach this.
pub(crate) fn emit_array_method_on_values(
    ctx: &mut FnCtx<'_>,
    property: &str,
    recv_box: &str,
    arg_vals: &[String],
) -> String {
    let blk = ctx.block();
    let recv_handle = unbox_to_i64(blk, recv_box);
    let result = match property {
        // ECMA-262 §23.1.3.10 `arr.flat(depth?)`. Default depth = 1. The
        // depth-aware path routes to `js_array_flat_depth` (handles 0 = shallow
        // copy, Infinity = full recursion); 0-arg keeps the `js_array_flat` fast
        // path.
        "flat" => match arg_vals.first() {
            None => blk.call(I64, "js_array_flat", &[(I64, &recv_handle)]),
            Some(depth) => blk.call(
                I64,
                "js_array_flat_depth",
                &[(I64, &recv_handle), (DOUBLE, depth)],
            ),
        },
        "flatMap" => {
            // 0-arg → runtime TypeError (pad undefined), not compile-fail.
            let cb_box = arg_or_undefined(arg_vals, 0);
            // #4091: throw TypeError for a non-callable callback before iterating.
            let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
            blk.call(
                I64,
                "js_array_flatMap",
                &[(I64, &recv_handle), (I64, &cb_handle)],
            )
        }
        "reduceRight" => {
            // 0-arg → runtime TypeError (callback validation on undefined),
            // not compile-fail.
            let cb_box = arg_or_undefined(arg_vals, 0);
            let (has_initial, initial_box) = match arg_vals.get(1) {
                Some(initial) => ("1", initial.clone()),
                None => ("0", "0.0".to_string()),
            };
            // #4091: throw TypeError for a non-callable callback before iterating.
            let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &cb_box)]);
            return blk.call(
                DOUBLE,
                "js_array_reduce_right",
                &[
                    (I64, &recv_handle),
                    (I64, &cb_handle),
                    (I32, has_initial),
                    (DOUBLE, &initial_box),
                ],
            );
        }
        "copyWithin" => {
            let target = arg_or_undefined(arg_vals, 0);
            let start = arg_vals
                .get(1)
                .cloned()
                .unwrap_or_else(|| double_literal(0.0));
            let (has_end, end) = match arg_vals.get(2) {
                Some(end) => ("1", end.clone()),
                None => ("0", "0.0".to_string()),
            };
            blk.call(
                I64,
                "js_array_copy_within",
                &[
                    (I64, &recv_handle),
                    (DOUBLE, &target),
                    (DOUBLE, &start),
                    (I32, has_end),
                    (DOUBLE, &end),
                ],
            )
        }
        "toSorted" => match arg_vals.first() {
            None => blk.call(I64, "js_array_to_sorted_default", &[(I64, &recv_handle)]),
            Some(comparator) => {
                // #2796: the comparator must be a function or undefined.
                let cmp = blk.call(I64, "js_validate_array_comparator", &[(DOUBLE, comparator)]);
                blk.call(
                    I64,
                    "js_array_to_sorted_with_comparator",
                    &[(I64, &recv_handle), (I64, &cmp)],
                )
            }
        },
        "toSpliced" => {
            // #2794: 0 args → shallow copy (start 0, deleteCount 0); 1 arg →
            // delete through the end (deleteCount +Infinity, clamped by the
            // runtime); 2+ → explicit count, the rest are inserted items.
            let start = arg_vals
                .first()
                .cloned()
                .unwrap_or_else(|| double_literal(0.0));
            let delete_count = match (arg_vals.len(), arg_vals.get(1)) {
                (_, Some(count)) => count.clone(),
                (0, None) => double_literal(0.0),
                (_, None) => double_literal(f64::INFINITY),
            };
            let items = arg_vals.get(2..).unwrap_or(&[]);
            let (items_ptr, items_len) = if items.is_empty() {
                ("null".to_string(), "0".to_string())
            } else {
                let buf = ctx.func.alloca_entry_array(DOUBLE, items.len());
                let blk = ctx.block();
                for (i, item) in items.iter().enumerate() {
                    let slot = blk.gep(DOUBLE, &buf, &[(I64, &i.to_string())]);
                    blk.store(DOUBLE, item, &slot);
                }
                (buf, items.len().to_string())
            };
            ctx.block().call(
                I64,
                "js_array_to_spliced",
                &[
                    (I64, &recv_handle),
                    (DOUBLE, &start),
                    (DOUBLE, &delete_count),
                    (PTR, &items_ptr),
                    (I32, &items_len),
                ],
            )
        }
        _ => blk.call(I64, "js_array_to_reversed", &[(I64, &recv_handle)]),
    };
    nanbox_pointer_inline(ctx.block(), &result)
}

/// `recv.<m>(callback, thisArg)`: the callback is called with `thisArg` as
/// its `this` (23.1.3.* / 23.2.3.*), which the dense one-argument helpers
/// cannot pass. `generic` is the `Array.prototype` algorithm over an
/// array-like (`js_arraylike_*`); it is the receiver's method only when the
/// receiver is an Array. A typed-array receiver's method is
/// `%TypedArray%.prototype.<m>` (its own element read, length and
/// TypedArraySpeciesCreate), and a receiver whose static type admits both
/// (`Uint32Array | number[]`) is decided by its value: both call the
/// receiver's own method through the dispatcher, which binds `thisArg`.
fn this_arg_call(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    recv_box: &str,
    property: &str,
    arg_vals: &[String],
    generic: &str,
) -> Result<String> {
    if !crate::type_analysis::is_plain_array_expr(ctx, object) {
        return emit_native_method_dispatch(ctx, recv_box, property, arg_vals);
    }
    Ok(ctx.block().call(
        DOUBLE,
        generic,
        &[
            (DOUBLE, recv_box),
            (DOUBLE, &arg_vals[0]),
            (DOUBLE, &arg_vals[1]),
        ],
    ))
}

/// `js_native_call_method(recv, name, name_len, argv, argc)` over already-lowered
/// argument values.
///
/// Shared by the iterator-protocol arm and the catch-all, which emitted the same
/// twenty lines twice. Every value it touches has already been re-read from the
/// operand group, and the buffer stores below are pure, so nothing here can go
/// stale before the dispatch call.
fn emit_native_method_dispatch(
    ctx: &mut FnCtx<'_>,
    recv_box: &str,
    property: &str,
    arg_vals: &[String],
) -> Result<String> {
    // A builtin method's key (`push` on a receiver the analysis calls an
    // array but HIR did not fold): the ordinary method site, whose miss on a
    // builtin receiver is the builtin's direct entry (`js_bm_<m><n>`: an
    // O(1) header proof, then the body) and whose probe calls a user method.
    if crate::expr::method_site::method_site_enabled(ctx, property, arg_vals.len())
        && crate::builtin_proto::builtin_method(property, arg_vals.len()).is_some()
    {
        return Ok(crate::lower_call::emit_native_method_str_dispatch(
            ctx, property, 0, recv_box, arg_vals,
        ));
    }
    let key_idx = ctx.strings.intern(property);
    let entry = ctx.strings.entry(key_idx);
    let bytes_global = format!("@{}", entry.bytes_global);
    let name_len_str = entry.byte_len.to_string();
    let (args_ptr, args_len) = if arg_vals.is_empty() {
        ("null".to_string(), "0".to_string())
    } else {
        let n = arg_vals.len();
        let buf_reg = ctx.func.alloca_entry_array(DOUBLE, n);
        for (i, a_val) in arg_vals.iter().enumerate() {
            let slot = ctx
                .block()
                .gep(DOUBLE, &buf_reg, &[(I64, &format!("{}", i))]);
            ctx.block().store(DOUBLE, a_val, &slot);
        }
        let ptr_reg = ctx.block().next_reg();
        ctx.block().emit_raw(format!(
            "{} = getelementptr [{} x double], ptr {}, i64 0, i64 0",
            ptr_reg, n, buf_reg
        ));
        (ptr_reg, n.to_string())
    };
    Ok(crate::lower_call::call_naming_callee(
        ctx,
        "js_native_call_method",
        &[
            (DOUBLE, recv_box),
            (PTR, &bytes_global),
            (I64, &name_len_str),
            (PTR, &args_ptr),
            (I64, &args_len),
        ],
    ))
}

#[cfg(test)]
mod tests {
    use super::lowered_arg_count;
    use perry_hir::Expr;

    fn args(n: usize) -> Vec<Expr> {
        (0..n).map(|i| Expr::Number(i as f64)).collect()
    }

    /// The operand contract, restated independently of the table so that
    /// changing one without the other is a red test rather than a silent
    /// change in which arguments get rooted.
    #[test]
    fn the_operand_table_matches_what_each_arm_consumes() {
        // (property, args supplied, arguments lowered)
        let cases: &[(&str, usize, usize)] = &[
            // Receiver-only: arguments are not evaluated at all today.
            ("reverse", 1, 0),
            // One leading argument.
            ("join", 0, 0),
            ("join", 1, 1),
            ("join", 2, 1),
            ("sort", 1, 1),
            ("flat", 1, 1),
            ("at", 3, 1),
            // Two leading arguments.
            ("map", 1, 1),
            ("map", 2, 2),
            ("map", 3, 2),
            ("slice", 2, 2),
            ("reduce", 2, 2),
            ("subarray", 2, 2),
            // Three.
            ("fill", 1, 1),
            ("fill", 3, 3),
            ("copyWithin", 3, 3),
            ("copyWithin", 4, 3),
            // `with` claims two only when its guarded arm fires; otherwise it
            // falls through to the variadic catch-all.
            ("with", 2, 2),
            ("with", 1, 1),
            // Variadic, and the no-arg methods whose extras are still evaluated.
            ("concat", 4, 4),
            ("unshift", 3, 3),
            ("splice", 5, 5),
            ("pop", 2, 2),
            ("shift", 1, 1),
            ("entries", 1, 1),
            // Live method dispatch forwards every argument to a user override.
            ("toString", 2, 2),
            ("next", 2, 2),
            ("someUserMethod", 3, 3),
        ];
        for (property, supplied, expected) in cases {
            let a = args(*supplied);
            assert_eq!(
                lowered_arg_count(property, &a),
                *expected,
                "{property} with {supplied} args"
            );
        }
    }

    /// An arm can only index a value the table produced, so the count must
    /// never exceed what the caller supplied — that is the difference between
    /// a benign over-count and a codegen panic.
    #[test]
    fn the_operand_table_never_claims_more_than_it_was_given() {
        for property in [
            "toString",
            "join",
            "map",
            "fill",
            "copyWithin",
            "with",
            "concat",
            "pop",
            "zzz",
        ] {
            for n in 0..5 {
                let a = args(n);
                assert!(lowered_arg_count(property, &a) <= n, "{property}/{n}");
            }
        }
    }
}
