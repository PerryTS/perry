//! Trailing `lower_call` branches:
//! - `console.log` / `console.info` / `console.warn` / …
//! - `Promise.resolve` / `.reject` / `.all` / `.race` / `.allSettled`
//!   plus `Array.fromAsync`
//! - Universal `js_native_call_method` PropertyGet dispatch
//! - Closure-call fallthrough (`recv()` where `recv` is a closure value)
//!
//! Plus the `util/types` predicate helper that bypasses the runtime
//! dispatcher for source-level `util.types.isPromise(x)` and friends after HIR
//! normalizes them to the `util/types` / `util.types` module keys.

use anyhow::Result;
use perry_hir::Expr;
use perry_hir::types::Type as HirType;

use crate::rooting::{
    any_operand_may_collect, operand_may_collect, with_operands_rooted, with_rooted_group,
};

use crate::expr::{
    FnCtx, TypedFeedbackContract, TypedFeedbackKind, emit_typed_feedback_register_site, lower_expr,
    nanbox_pointer_inline,
};
use crate::nanbox::{POINTER_MASK_I64, double_literal};
use crate::type_analysis::{is_global_constructor_expr, receiver_class_name};
use crate::types::{DOUBLE, I64, PTR};

use super::{try_emit_buffer_equals_intrinsic, try_emit_buffer_read_intrinsic};

#[path = "console_promise/util_types.rs"]
mod util_types;
use util_types::lower_console_args;
use util_types::lower_util_types_predicate_arg;

pub fn try_lower_console_call(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    if let Expr::PropertyGet { property, .. } = callee {
        if perry_hir::method_call::console_method(callee).is_some() {
            // The intrinsic is what `console.<m>` holds only where the facts
            // prove it; elsewhere read the property and call its value.
            if !crate::builtin_proto::console_intrinsic_proven(ctx, callee) {
                return crate::builtin_proto::lower_console_generic_call(ctx, property, args)
                    .map(Some);
            }
            // Catch-all for the entire console.* surface. Most of
            // them are best-effort: we route the args through
            // js_console_log_dynamic so the user at least sees the
            // values, then return undefined-as-double. Spec-compliant
            // dispatch (separate stderr for warn/error, dir's depth
            // option, table's tabular layout) is a future improvement.
            // Inspector console methods are no-ops, but JavaScript still
            // evaluates every argument before invoking them. Keep arguments
            // in source order and suppress output from the methods themselves.
            if matches!(property.as_str(), "profile" | "profileEnd" | "timeStamp") {
                for arg in args {
                    let _ = lower_expr(ctx, arg)?;
                }
                ctx.block().call_void("js_console_noop", &[]);
                return Ok(Some(double_literal(f64::from_bits(
                    crate::nanbox::TAG_UNDEFINED,
                ))));
            }
            // Zero-arg console.* calls — handle the truly nullary
            // methods (groupEnd, clear) and the dataless variants of
            // log/info/warn/error/debug (which print nothing). Methods
            // with meaningful zero-arg semantics (count, countReset,
            // time, timeEnd, timeLog with the implicit "default" label)
            // intentionally fall through to the dedicated handler below.
            if args.is_empty() {
                match property.as_str() {
                    "groupEnd" => {
                        ctx.block().call_void("js_console_group_end", &[]);
                        return Ok(Some(double_literal(f64::from_bits(
                            crate::nanbox::TAG_UNDEFINED,
                        ))));
                    }
                    "clear" => {
                        ctx.block().call_void("js_console_clear", &[]);
                        return Ok(Some(double_literal(f64::from_bits(
                            crate::nanbox::TAG_UNDEFINED,
                        ))));
                    }
                    "group" | "groupCollapsed" => {
                        ctx.block().call_void("js_console_group_begin", &[]);
                        return Ok(Some(double_literal(f64::from_bits(
                            crate::nanbox::TAG_UNDEFINED,
                        ))));
                    }
                    "count" | "countReset" | "time" | "timeEnd" | "timeLog" => {
                        // Fall through to the dedicated handler below
                        // which calls the runtime with the implicit
                        // "default" label.
                    }
                    "log" | "info" | "debug" | "dirxml" => {
                        // Issue #557: zero-arg console.log()/info()/debug()
                        // emits a newline to stdout (matches Node/bun). The
                        // *_spread runtime fns already print just `\n` when
                        // their arg is null, so pass i64 0 directly.
                        ctx.block()
                            .call_void("js_console_log_spread", &[(I64, "0")]);
                        return Ok(Some(double_literal(f64::from_bits(
                            crate::nanbox::TAG_UNDEFINED,
                        ))));
                    }
                    "warn" => {
                        ctx.block()
                            .call_void("js_console_warn_spread", &[(I64, "0")]);
                        return Ok(Some(double_literal(f64::from_bits(
                            crate::nanbox::TAG_UNDEFINED,
                        ))));
                    }
                    "error" => {
                        ctx.block()
                            .call_void("js_console_error_spread", &[(I64, "0")]);
                        return Ok(Some(double_literal(f64::from_bits(
                            crate::nanbox::TAG_UNDEFINED,
                        ))));
                    }
                    "trace" => {
                        let val = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                        ctx.block().call_void("js_console_trace", &[(DOUBLE, &val)]);
                        return Ok(Some(double_literal(f64::from_bits(
                            crate::nanbox::TAG_UNDEFINED,
                        ))));
                    }
                    _ => {
                        // Other zero-arg console.* methods (dir, assert,
                        // etc.) — print nothing.
                        return Ok(Some(double_literal(f64::from_bits(
                            crate::nanbox::TAG_UNDEFINED,
                        ))));
                    }
                }
            }
            // console.group / groupCollapsed with a label — push
            // indent level and print the label.
            if matches!(property.as_str(), "group" | "groupCollapsed") {
                for a in args {
                    let v = lower_expr(ctx, a)?;
                    ctx.block()
                        .call_void("js_console_log_dynamic", &[(DOUBLE, &v)]);
                }
                ctx.block().call_void("js_console_group_begin", &[]);
                return Ok(Some(double_literal(f64::from_bits(
                    crate::nanbox::TAG_UNDEFINED,
                ))));
            }
            // console.trace([msg]) — `js_console_trace` formats the
            // optional message and emits a native backtrace to stderr
            // (issue #20).
            if property == "trace" {
                if args.is_empty() {
                    let val = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                    ctx.block().call_void("js_console_trace", &[(DOUBLE, &val)]);
                } else {
                    let cap = (args.len() as u32).to_string();
                    with_rooted_group(ctx, 0, |ctx, group| {
                        let acc = group.begin_array(ctx, &cap);
                        for arg in args.iter() {
                            let v = lower_expr(ctx, arg)?;
                            group.push_array(ctx, acc, &v);
                        }
                        let current_arr = group.read_array(ctx, acc);
                        ctx.block()
                            .call_void("js_console_trace_spread", &[(I64, &current_arr)]);
                        Ok(())
                    })?;
                }
                return Ok(Some(double_literal(f64::from_bits(
                    crate::nanbox::TAG_UNDEFINED,
                ))));
            }
            // console.table(data[, properties]) — dedicated table renderer.
            //
            // #7649, two defects in five lines. `data` was lowered into a bare
            // SSA register and then held across `properties`' lowering, which is
            // arbitrary user code: `console.table(makeRows(), [churn()])` emits
            // `%r1 = call @makeRows`, `%r2 = call @churn`, then reads `%r1` —
            // and `root_reload` structurally cannot repair it, because a call
            // result has no slot to be re-read from (#7280 taxonomy (c)+(d)).
            // And the arity gate rejected three or more arguments, so
            // `console.table(rows, cols, x)` fell through to the generic
            // multi-arg console.log arm and printed the array instead of a
            // table. Node ignores the surplus arguments; it does not stop being
            // `console.table`.
            if property == "table" && !args.is_empty() {
                with_rooted_group(ctx, args.len(), |ctx, group| {
                    let values = lower_console_args(ctx, group, args)?;
                    if values.len() >= 2 {
                        ctx.block().call_void(
                            "js_console_table_with_properties",
                            &[(DOUBLE, &values[0]), (DOUBLE, &values[1])],
                        );
                    } else {
                        ctx.block()
                            .call_void("js_console_table", &[(DOUBLE, &values[0])]);
                    }
                    Ok(())
                })?;
                return Ok(Some(double_literal(f64::from_bits(
                    crate::nanbox::TAG_UNDEFINED,
                ))));
            }
            // console.time(label) / timeEnd(label) / timeLog(label) —
            // dedicated timer functions that track per-label Instants
            // in a thread-local HashMap. Without this dispatch the
            // label got routed through js_console_log_dynamic and just
            // printed the string, losing the elapsed-time output.
            if matches!(
                property.as_str(),
                "time" | "timeEnd" | "timeLog" | "count" | "countReset"
            ) && !args.is_empty()
            {
                if property == "timeLog" && args.len() > 1 {
                    // The label is an evaluated temporary held across the extra
                    // arguments' evaluation, so it is rooted alongside the
                    // accumulator (#6951) — both in one scope, released once.
                    with_rooted_group(ctx, 1, |ctx, group| {
                        let label = group.lower(ctx, &args[0], true)?;
                        let cap = ((args.len() - 1) as u32).to_string();
                        let acc = group.begin_array(ctx, &cap);
                        for arg in args.iter().skip(1) {
                            let extra = lower_expr(ctx, arg)?;
                            group.push_array(ctx, acc, &extra);
                        }
                        let current_arr = group.read_array(ctx, acc);
                        let v = group.reread(ctx, label)?;
                        ctx.block().call_void(
                            "js_console_time_log_spread",
                            &[(DOUBLE, &v), (I64, &current_arr)],
                        );
                        Ok(())
                    })?;
                    return Ok(Some(double_literal(f64::from_bits(
                        crate::nanbox::TAG_UNDEFINED,
                    ))));
                }
                let runtime_fn = match property.as_str() {
                    "time" => "js_console_time_value",
                    "timeEnd" => "js_console_time_end_value",
                    "timeLog" => "js_console_time_log_value",
                    "count" => "js_console_count_value",
                    "countReset" => "js_console_count_reset_value",
                    _ => unreachable!(),
                };
                // #7649's sibling: only the label is used, but every argument
                // is EVALUATED, because node evaluates the whole list before
                // the call. `console.time("t", sideEffect())` used to lower
                // `args[0]` alone and drop the rest on the floor — the side
                // effect simply never happened. With a single argument nothing
                // is rooted and the emitted IR is unchanged.
                with_rooted_group(ctx, args.len(), |ctx, group| {
                    let values = lower_console_args(ctx, group, args)?;
                    ctx.block().call_void(runtime_fn, &[(DOUBLE, &values[0])]);
                    Ok(())
                })?;
                return Ok(Some(double_literal(f64::from_bits(
                    crate::nanbox::TAG_UNDEFINED,
                ))));
            }
            // Zero-arg time* / count* use the default label "default".
            if matches!(
                property.as_str(),
                "time" | "timeEnd" | "timeLog" | "count" | "countReset"
            ) && args.is_empty()
            {
                let sp_idx = ctx.strings.intern("default");
                let sp_global = format!("@{}", ctx.strings.entry(sp_idx).handle_global);
                let blk = ctx.block();
                let sp_box = blk.load(DOUBLE, &sp_global);
                let handle = blk.call(I64, "js_get_string_pointer_unified", &[(DOUBLE, &sp_box)]);
                let runtime_fn = match property.as_str() {
                    "time" => "js_console_time",
                    "timeEnd" => "js_console_time_end",
                    "timeLog" => "js_console_time_log",
                    "count" => "js_console_count",
                    "countReset" => "js_console_count_reset",
                    _ => unreachable!(),
                };
                blk.call_void(runtime_fn, &[(I64, &handle)]);
                return Ok(Some(double_literal(f64::from_bits(
                    crate::nanbox::TAG_UNDEFINED,
                ))));
            }
            // console.assert(cond[, ...messages]) — runtime helper
            // checks the condition and only prints "Assertion failed: msg"
            // when cond is falsy. Without this dedicated dispatch, the call
            // fell through to the multi-arg console.log path which
            // printed both cond and messages unconditionally ("true should
            // not appear" / "false assertion failed message").
            //
            // Two shapes:
            //   1. 0–1 message args → js_console_assert(cond, msg_ptr)
            //   2. 2+ message args  → bundle into array, call
            //      js_console_assert_spread(cond, arr_ptr) which formats
            //      each element with format_jsvalue and joins with spaces.
            if property == "assert" {
                let cond_v = if args.is_empty() {
                    double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                } else {
                    lower_expr(ctx, &args[0])?
                };
                if args.len() <= 1 {
                    ctx.block()
                        .call_void("js_console_assert", &[(DOUBLE, &cond_v), (I64, "0")]);
                } else {
                    // Multi-arg messages: bundle args[1..] into a heap
                    // array and call the spread variant. The condition is an
                    // evaluated temporary held across every message's
                    // evaluation, so it shares the accumulator's scope.
                    with_rooted_group(ctx, 1, |ctx, group| {
                        let cond = group.adopt(ctx, &args[0], &cond_v, true);
                        let cap = ((args.len() - 1) as u32).to_string();
                        let acc = group.begin_array(ctx, &cap);
                        for arg in args.iter().skip(1) {
                            let v = lower_expr(ctx, arg)?;
                            group.push_array(ctx, acc, &v);
                        }
                        let current_arr = group.read_array(ctx, acc);
                        let cond_v = group.reread(ctx, cond)?;
                        ctx.block().call_void(
                            "js_console_assert_spread",
                            &[(DOUBLE, &cond_v), (I64, &current_arr)],
                        );
                        Ok(())
                    })?;
                }
                return Ok(Some(double_literal(f64::from_bits(
                    crate::nanbox::TAG_UNDEFINED,
                ))));
            }
            // console.dir(obj[, options]) — always routes through
            // `js_console_dir_with_options` so the runtime can apply Node's
            // dir-specific defaults (depth=2 #1199, showHidden=false #1200,
            // customInspect=false #1201). Missing `options` arg becomes
            // `undefined` and the option decoders fall back to their
            // Node-compatible defaults.
            //
            // #7649, and the non-GC half is the one that shows up in output.
            // `args[2..]` were lowered AFTER the call that produces the print,
            // so `console.dir(x, y, sideEffect())` printed the object and only
            // then ran `sideEffect` — node runs it first, because it evaluates
            // the whole argument list before invoking anything. The GC half is
            // `console.table`'s: `obj` was held in a bare register across
            // `options`' lowering.
            if property == "dir" && !args.is_empty() {
                with_rooted_group(ctx, args.len(), |ctx, group| {
                    let values = lower_console_args(ctx, group, args)?;
                    let undef = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                    let opts = values.get(1).cloned().unwrap_or(undef);
                    ctx.block().call_void(
                        "js_console_dir_with_options",
                        &[(DOUBLE, &values[0]), (DOUBLE, &opts)],
                    );
                    Ok(())
                })?;
                return Ok(Some(double_literal(f64::from_bits(
                    crate::nanbox::TAG_UNDEFINED,
                ))));
            }
            // Single-arg fast path: just print directly. Pre-fix #345 this
            // ignored the `property` and always called `js_console_log_*`,
            // which collapsed `console.error("x")` and `console.warn("x")`
            // onto stdout. Dispatch on property so each console method
            // routes to its matching runtime fn (and stream).
            if args.len() == 1 {
                let arg = &args[0];
                let v = if let Some(v) = lower_util_types_predicate_arg(ctx, arg)? {
                    v
                } else {
                    lower_expr(ctx, arg)?
                };
                let runtime_fn = match property.as_str() {
                    "info" => "js_console_info_spread",
                    "debug" => "js_console_debug_spread",
                    "warn" => "js_console_warn_spread",
                    "error" => "js_console_error_spread",
                    _ => "js_console_log_spread",
                };
                // The accumulator is allocated AFTER the argument, so
                // `js_console_args_alloc` is itself a collection point with `v` live
                // only in an SSA register. Root `v` across it (#6951). One
                // release drops the value's slot and the accumulator's — a
                // truncate is a stack cut, not a single pop.
                with_rooted_group(ctx, 1, |ctx, group| {
                    let held = group.adopt(ctx, arg, &v, true);
                    let acc = group.begin_console_args(ctx, "1");
                    let v = group.reread(ctx, held)?;
                    group.push_console_arg(ctx, acc, &v);
                    let current_arr = group.read_array(ctx, acc);
                    ctx.block().call_void(runtime_fn, &[(I64, &current_arr)]);
                    Ok(())
                })?;
                return Ok(Some(double_literal(f64::from_bits(
                    crate::nanbox::TAG_UNDEFINED,
                ))));
            }
            // Multi-arg: bundle all args into a heap array and call
            // js_console_log_spread, which uses the runtime's
            // format_jsvalue (Node-style util.inspect output for
            // objects/arrays). This is more accurate than
            // js_jsvalue_to_string which only does the JS toString
            // protocol (returns "[object Object]" for plain objects).
            //
            // #6951: the accumulator is the only reference to every argument
            // already pushed, and it lives in an SSA register across the
            // evaluation of every argument still to come. `console.log("label",
            // allocatingCall())` therefore lost its label — the array was swept
            // mid-statement and the following push landed in recycled memory.
            // Keep it in a temp root and re-read it, so it survives and follows
            // an evacuating cycle.
            let cap = (args.len() as u32).to_string();
            let runtime_fn = match property.as_str() {
                "info" => "js_console_info_spread",
                "debug" => "js_console_debug_spread",
                "warn" => "js_console_warn_spread",
                "error" => "js_console_error_spread",
                _ => "js_console_log_spread",
            };
            with_rooted_group(ctx, 0, |ctx, group| {
                let acc = group.begin_console_args(ctx, &cap);
                for arg in args.iter() {
                    let v = if let Some(v) = lower_util_types_predicate_arg(ctx, arg)? {
                        v
                    } else {
                        lower_expr(ctx, arg)?
                    };
                    group.push_console_arg(ctx, acc, &v);
                }
                let current_arr = group.read_array(ctx, acc);
                ctx.block().call_void(runtime_fn, &[(I64, &current_arr)]);
                Ok(())
            })?;
            return Ok(Some(double_literal(f64::from_bits(
                crate::nanbox::TAG_UNDEFINED,
            ))));
        }
    }
    Ok(None)
}

pub fn try_lower_promise_static_call(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    // -------- Promise.resolve / reject / all / race / allSettled --------
    //
    // The HIR doesn't have dedicated PromiseResolve/Reject variants. Depending
    // on the lowering path they appear either as a bare GlobalGet receiver or
    // as `globalThis.Promise.<method>`.
    if let Expr::PropertyGet {
        object, property, ..
    } = callee
    {
        if is_global_constructor_expr(object, "Promise") {
            match property.as_str() {
                "resolve" => {
                    let value = if args.is_empty() {
                        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                    } else {
                        lower_expr(ctx, &args[0])?
                    };
                    let blk = ctx.block();
                    let handle = blk.call(I64, "js_promise_resolved", &[(DOUBLE, &value)]);
                    return Ok(Some(nanbox_pointer_inline(blk, &handle)));
                }
                "reject" => {
                    let reason = if args.is_empty() {
                        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                    } else {
                        lower_expr(ctx, &args[0])?
                    };
                    let blk = ctx.block();
                    let handle = blk.call(I64, "js_promise_rejected", &[(DOUBLE, &reason)]);
                    return Ok(Some(nanbox_pointer_inline(blk, &handle)));
                }
                "all" | "race" | "allSettled" | "any" => {
                    // Issue #2822: the combinators accept any iterable and must
                    // reject with `TypeError` for non-iterable / omitted input
                    // (`undefined` is not iterable). Pass the boxed argument
                    // value to the `*_iterable` runtime entry points, which
                    // coerce iterables to an array and produce the rejected
                    // Promise otherwise. A missing argument lowers to
                    // `undefined` so the runtime rejects it just like Node.
                    let value = if args.is_empty() {
                        double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))
                    } else {
                        lower_expr(ctx, &args[0])?
                    };
                    let runtime_fn = match property.as_str() {
                        "all" => "js_promise_all_iterable",
                        "race" => "js_promise_race_iterable",
                        "any" => "js_promise_any_iterable",
                        _ => "js_promise_all_settled_iterable",
                    };
                    let blk = ctx.block();
                    let handle = blk.call(I64, runtime_fn, &[(DOUBLE, &value)]);
                    return Ok(Some(nanbox_pointer_inline(blk, &handle)));
                }
                "withResolvers" => {
                    // Promise.withResolvers<T>() returns { promise, resolve, reject }.
                    // We create a pending promise and return an object with
                    // the promise + resolve/reject closures.
                    let blk = ctx.block();
                    let handle = blk.call(I64, "js_promise_with_resolvers", &[]);
                    return Ok(Some(nanbox_pointer_inline(blk, &handle)));
                }
                "try" => {
                    // #7154's accumulator shape verbatim, with the callback on
                    // top of it. `current_arr` was a raw `*mut ArrayHeader` in a
                    // bare SSA register threaded through the push loop, holding
                    // the only reference to everything pushed so far while the
                    // NEXT argument — arbitrary user code — was lowered; and
                    // `callback` sat in another bare register across
                    // `js_array_alloc`, every push and every one of those
                    // lowerings. Identical to the `namespace_call.rs` rest-path
                    // defect slice 5 found, which printed a wrong answer on the
                    // default build with no GC instrumentation at all.
                    let extra_count = args.len().saturating_sub(1);
                    let handle = with_rooted_group(ctx, 1, |ctx, group| {
                        let callback = match args.first() {
                            Some(cb) => Some(group.lower(ctx, cb, true)?),
                            None => None,
                        };
                        let acc = group.begin_array(ctx, &extra_count.to_string());
                        for arg in args.iter().skip(1) {
                            let value = lower_expr(ctx, arg)?;
                            group.push_array(ctx, acc, &value);
                        }
                        let current_arr = group.read_array(ctx, acc);
                        let callback = match callback {
                            Some(i) => group.reread(ctx, i)?,
                            None => double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)),
                        };
                        Ok(ctx.block().call(
                            I64,
                            "js_promise_try",
                            &[(DOUBLE, &callback), (I64, &current_arr)],
                        ))
                    })?;
                    let blk = ctx.block();
                    return Ok(Some(nanbox_pointer_inline(blk, &handle)));
                }
                _ => {}
            }
        }
        // `Array.fromAsync(input, mapFn?, thisArg?)` — Node 22+ static method.
        if is_global_constructor_expr(object, "Array") && property == "fromAsync" {
            // Operand-to-operand windows, three deep: `input` was held in a bare
            // register across `mapFn`'s and `thisArg`'s lowering and `mapFn`
            // across `thisArg`'s, both of which are arbitrary user code.
            // #7280 taxonomy (c), which `root_reload` cannot repair.
            //
            // One re-read point serves: all three are consumed by the single
            // `js_array_from_async` below. `take(3)` keeps this a pure rooting
            // fix — surplus arguments are not evaluated here today, which is a
            // separate (node-visible) defect shared with the `Promise.*` statics
            // above, and changing it belongs with theirs.
            let operands: Vec<&Expr> = args.iter().take(3).collect();
            return with_operands_rooted(ctx, &operands, |ctx, values| {
                let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
                let input = values.first().cloned().unwrap_or_else(|| undefined.clone());
                let map_fn = values.get(1).cloned().unwrap_or_else(|| undefined.clone());
                let this_arg = values.get(2).cloned().unwrap_or(undefined);
                Ok(Some(ctx.block().call(
                    DOUBLE,
                    "js_array_from_async",
                    &[(DOUBLE, &input), (DOUBLE, &map_fn), (DOUBLE, &this_arg)],
                )))
            });
        }
    }
    Ok(None)
}

/// [`emit_native_method_str_dispatch_with`] with the One Path method site:
/// the universal dispatch point for a user method call.
pub(crate) fn emit_native_method_str_dispatch(
    ctx: &mut FnCtx<'_>,
    property: &str,
    call_byte_offset: u32,
    recv_box: &str,
    lowered_args: &[String],
) -> String {
    emit_native_method_str_dispatch_with(
        ctx,
        property,
        call_byte_offset,
        recv_box,
        lowered_args,
        true,
        &[],
    )
}

/// [`emit_native_method_str_dispatch`] whose site first compares the
/// receiver against the completed shapes in `lanes` and calls their bodies
/// directly (step 5C static ConstFn lanes).
fn emit_native_method_str_dispatch_lanes(
    ctx: &mut FnCtx<'_>,
    property: &str,
    call_byte_offset: u32,
    recv_box: &str,
    lowered_args: &[String],
    lanes: &[crate::codegen::static_constfn::StaticMethodLane],
) -> String {
    emit_native_method_str_dispatch_with(
        ctx,
        property,
        call_byte_offset,
        recv_box,
        lowered_args,
        true,
        lanes,
    )
}

/// The dispatcher alone, for the non-string arm of a tag-guarded String
/// method no other builtin family holds.
pub(crate) fn emit_native_method_str_dispatch_plain(
    ctx: &mut FnCtx<'_>,
    property: &str,
    call_byte_offset: u32,
    recv_box: &str,
    lowered_args: &[String],
) -> String {
    emit_native_method_str_dispatch_with(
        ctx,
        property,
        call_byte_offset,
        recv_box,
        lowered_args,
        false,
        &[],
    )
}

/// Emit the universal by-id method dispatcher for an already-evaluated and
/// rooted receiver plus already-evaluated arguments.
///
/// Kept separate from the eligibility tower below so a tag-guarded String
/// fast path can use the identical non-string arm without re-evaluating its
/// receiver (#7673).
fn emit_native_method_str_dispatch_with(
    ctx: &mut FnCtx<'_>,
    property: &str,
    call_byte_offset: u32,
    recv_box: &str,
    lowered_args: &[String],
    site: bool,
    lanes: &[crate::codegen::static_constfn::StaticMethodLane],
) -> String {
    // Pass a tagged pointer to the immutable StringPool dispatch descriptor.
    // A GC-backed string handle belongs to the main thread's arena and cannot
    // be resolved safely by a `perry/thread` worker executing this closure.
    // `f.bind(...)` on a base-shape function is the builtin
    // (`expr/function_bind.rs`); this dispatch is its miss.
    if property == "bind" {
        return crate::expr::function_bind::emit_bind_call(ctx, recv_box, lowered_args, |ctx| {
            emit_native_method_dispatch_generic(
                ctx,
                property,
                call_byte_offset,
                recv_box,
                lowered_args,
                site,
                lanes,
            )
        });
    }
    emit_native_method_dispatch_generic(
        ctx,
        property,
        call_byte_offset,
        recv_box,
        lowered_args,
        site,
        lanes,
    )
}

/// [`emit_native_method_str_dispatch_with`] past its `bind` lowering.
fn emit_native_method_dispatch_generic(
    ctx: &mut FnCtx<'_>,
    property: &str,
    call_byte_offset: u32,
    recv_box: &str,
    lowered_args: &[String],
    site: bool,
    lanes: &[crate::codegen::static_constfn::StaticMethodLane],
) -> String {
    let key_idx = ctx.strings.intern(property);
    let dispatch_global = ctx.strings.static_dispatch_global(key_idx);
    let method_id = crate::strings::emit_static_dispatch_id(ctx.block(), &dispatch_global);
    // The alloca MUST live in the entry block. An alloca in a loop body lowers
    // to a runtime stack adjustment which is never restored (#167).
    let site_id = emit_typed_feedback_register_site(
        ctx,
        TypedFeedbackKind::MethodCall,
        property,
        TypedFeedbackContract::method_call(),
    );
    // Arguments are already lowered, so a nested call can no longer shadow
    // this call's source location.
    crate::expr::calls::emit_call_location_at(ctx, call_byte_offset);
    if site && crate::expr::method_site::method_site_enabled(ctx, property, lowered_args.len()) {
        // The One Path: shape compare, slot (or memoized inherited closure),
        // direct call. Its miss performs the dispatch below.
        return crate::expr::method_site::emit_method_site(
            ctx,
            property,
            recv_box,
            lowered_args,
            &site_id,
            &method_id,
            lanes,
        );
    }
    let (args_ptr, args_len_str) = emit_method_args_buffer(ctx, lowered_args);
    call_naming_callee(
        ctx,
        "js_typed_feedback_native_call_method_by_id",
        &[
            (I64, &site_id),
            (DOUBLE, recv_box),
            (I64, &method_id),
            (PTR, &args_ptr),
            (I64, &args_len_str),
        ],
    )
}

/// Call the runtime `entry`, or its `_text` sibling with the pending callee
/// text appended when this call site names its callee (`o.foo`), so the
/// entry's not-a-function TypeError prints it.
pub(crate) fn call_naming_callee(
    ctx: &mut FnCtx<'_>,
    entry: &str,
    operands: &[(crate::types::LlvmType, &str)],
) -> String {
    let text = ctx.strings.pending_callee_text_operand();
    if text == "null" {
        return ctx.block().call(DOUBLE, entry, operands);
    }
    let mut operands = operands.to_vec();
    operands.push((PTR, &text));
    ctx.block()
        .call(DOUBLE, &format!("{entry}_text"), &operands)
}

/// The `[N x double]` argument buffer the by-id dispatcher reads.
pub(crate) fn emit_method_args_buffer(
    ctx: &mut FnCtx<'_>,
    lowered_args: &[String],
) -> (String, String) {
    if lowered_args.is_empty() {
        return ("null".to_string(), "0".to_string());
    }
    // The alloca MUST live in the entry block. An alloca in a loop body lowers
    // to a runtime stack adjustment which is never restored (#167).
    let n = lowered_args.len();
    let buf_reg = ctx.func.alloca_entry_array(DOUBLE, n);
    let blk = ctx.block();
    for (i, value) in lowered_args.iter().enumerate() {
        let slot = blk.gep(DOUBLE, &buf_reg, &[(I64, &i.to_string())]);
        blk.store(DOUBLE, value, &slot);
    }
    (buf_reg, n.to_string())
}

/// The split method site's call half below the arguments: the typed-feedback
/// site the by-name dispatch hands the dispatcher and
/// [`crate::expr::method_site::emit_method_site_call`], whose dispatcher path
/// alone fills the argument buffer. `recv_box` and `value` are re-read from
/// their roots.
#[allow(clippy::too_many_arguments)]
pub(crate) fn emit_split_call_half(
    ctx: &mut FnCtx<'_>,
    lookup: &crate::expr::method_site::SiteLookup,
    recv_box: &str,
    value: &str,
    lowered_args: &[String],
    property: &str,
    call_byte_offset: u32,
    method_id: &str,
) -> String {
    let site_id = emit_typed_feedback_register_site(
        ctx,
        TypedFeedbackKind::MethodCall,
        property,
        TypedFeedbackContract::method_call(),
    );
    crate::expr::calls::emit_call_location_at(ctx, call_byte_offset);
    crate::expr::method_site::emit_method_site_call(
        ctx,
        lookup,
        recv_box,
        value,
        lowered_args,
        &site_id,
        method_id,
        |ctx| emit_method_args_buffer(ctx, lowered_args),
    )
}

pub(super) fn lower_arguments_apply_site(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    args: &[Expr],
    offset: u32,
) -> Result<String> {
    lower_split_method_call(ctx, object, "apply", args, offset, &[], None, None)
}

/// `recv.m(args)` whose arguments can run code (#11910): the method site's
/// lookup half runs BEFORE the arguments (ECMA-262 13.3.6.1 reads `recv.m`
/// first), its loaded value is rooted across them, and the call half follows.
///
/// Rooting windows: the receiver is live across the lookup (whose miss can
/// run a getter) and every argument, so it is always rooted; the looked-up
/// value across the arguments; each argument across the ones after it, as in
/// the fused form (the value call roots its own arguments across its rebind).
pub(crate) fn lower_split_method_call(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    property: &str,
    args: &[Expr],
    call_byte_offset: u32,
    lanes: &[crate::codegen::static_constfn::StaticMethodLane],
    optional: Option<&Expr>,
    continuation: Option<(perry_hir::types::LocalId, &Expr)>,
) -> Result<String> {
    // MAPMIXED: taken before the receiver or an argument lowers a call.
    let map_arm = std::mem::take(&mut ctx.map_kind_arm);
    let arg_collects: Vec<bool> = args.iter().map(|a| operand_may_collect(ctx, a)).collect();
    // The optional call's guard runs between the lookup and the arguments.
    let any_arg_collects = arg_collects.iter().any(|&c| c) || optional.is_some();
    with_rooted_group(ctx, args.len() + 2, |ctx, group| {
        let recv = lower_expr(ctx, object)?;
        let recv_i = group.adopt(ctx, object, &recv, true);
        let key_idx = ctx.strings.intern(property);
        let dispatch_global = ctx.strings.static_dispatch_global(key_idx);
        let method_id = crate::strings::emit_static_dispatch_id(ctx.block(), &dispatch_global);
        // A getter or a nullish receiver throws from the lookup.
        crate::expr::calls::emit_call_location_at(ctx, call_byte_offset);
        ctx.map_kind_arm = map_arm;
        // A plain Buffer reads its builtin accessor, which the call then runs
        // whatever an argument does to the member.
        let numeric = match optional {
            None => super::buffer_numeric::Accessor::of(property, args),
            Some(_) => None,
        }
        .map(|accessor| (accessor, accessor.emit_plain_test(ctx, &recv)));
        let lookup = match &numeric {
            Some((_, plain)) => crate::expr::method_site::emit_method_site_lookup_unless(
                ctx, property, &recv, &method_id, lanes, plain,
            ),
            None => crate::expr::method_site::emit_method_site_lookup(
                ctx, property, &recv, &method_id, lanes,
            ),
        };
        ctx.map_kind_arm = false;
        let value = lookup.value.clone();
        let value_root =
            group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, &value, any_arg_collects);
        // `recv.m?.(args)`: short-circuit on the value the lookup read. A
        // receiver whose read is unobservable (by-name modes) has no value
        // in hand; its guard (`recv.m == null`) re-reads it, which nothing
        // can observe.
        let short = match optional {
            Some(guard) => Some(crate::expr::method_site::emit_lookup_nullish(
                ctx,
                &value,
                |ctx| Ok(crate::lower_conditional::lower_expr_with_truthy(ctx, guard)?.1),
            )?),
            None => None,
        };
        let short_blocks = short.map(|short| {
            let undef_idx = ctx.new_block("optcall.short");
            let call_idx = ctx.new_block("optcall.call");
            let merge_idx = ctx.new_block("optcall.merge");
            let undef_l = ctx.block_label(undef_idx);
            let call_l = ctx.block_label(call_idx);
            ctx.block().cond_br(&short, &undef_l, &call_l);
            ctx.current_block = call_idx;
            (undef_idx, merge_idx)
        });
        // G8: `f.apply(x, arguments)` on a deferred binding reads its slot
        // at the site: the bundle while the object is unborn.
        let apply_bundle = (property == "apply" && args.len() == 2)
            .then(|| crate::codegen::arguments::deferred_forward_apply_binding(ctx, &args[1]))
            .flatten();
        let mut arg_idx = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            if i == 1 && apply_bundle.is_some() {
                continue;
            }
            let collects = arg_collects[i + 1..].iter().any(|&c| c);
            arg_idx.push(group.lower(ctx, a, collects)?);
        }
        let recv_box = group.reread(ctx, recv_i)?;
        let value = group.reread_emitted(ctx, value_root);
        let mut lowered_args = Vec::with_capacity(args.len());
        for &i in &arg_idx {
            lowered_args.push(group.reread(ctx, i)?);
        }
        if let Some(id) = apply_bundle {
            lowered_args.push(crate::codegen::arguments::emit_deferred_binding_value(
                ctx, id,
            ));
        }
        let forward = apply_bundle.is_some()
            || property == "apply"
                && args.len() == 2
                && matches!(crate::type_analysis::static_type_of(ctx, &args[1]),
                Some(perry_hir::types::Type::Named(name)) if name == "__perry_arguments_object");
        let r = if forward {
            let result = ctx.block().call(
                DOUBLE,
                "js_arguments_forward_apply",
                &[
                    (DOUBLE, &value),
                    (DOUBLE, &recv_box),
                    (DOUBLE, &lowered_args[0]),
                    (DOUBLE, &lowered_args[1]),
                ],
            );
            let bits = ctx.block().bitcast_double_to_i64(&result);
            let miss = ctx
                .block()
                .icmp_eq(I64, &bits, &crate::nanbox::TAG_HOLE.to_string());
            let cold = ctx.new_block("arguments.apply.override");
            let hot = ctx.current_block;
            let merge = ctx.new_block("arguments.apply.merge");
            let cold_label = ctx.block_label(cold);
            let merge_label = ctx.block_label(merge);
            ctx.block().cond_br(&miss, &cold_label, &merge_label);
            ctx.current_block = cold;
            // An unborn binding's object is born here, for the ordinary call
            // (the bundle was only ever passed to the intrinsic apply); the
            // birth collects, so every operand is read again below it.
            let (recv_box, value, lowered_args) = match apply_bundle {
                Some(id) => {
                    crate::codegen::arguments::ensure_arguments_object(ctx, id);
                    let recv_box = group.reread(ctx, recv_i)?;
                    let value = group.reread_emitted(ctx, value_root);
                    let mut lowered = Vec::with_capacity(2);
                    for &i in &arg_idx {
                        lowered.push(group.reread(ctx, i)?);
                    }
                    lowered.push(crate::codegen::arguments::emit_deferred_binding_value(
                        ctx, id,
                    ));
                    (recv_box, value, lowered)
                }
                None => (recv_box, value, lowered_args),
            };
            let value = emit_split_call_half(
                ctx,
                &lookup,
                &recv_box,
                &value,
                &lowered_args,
                property,
                call_byte_offset,
                &method_id,
            );
            let cold_end = ctx.current_block;
            ctx.block().br(&merge_label);
            ctx.current_block = merge;
            let hot_label = ctx.block_label(hot);
            let cold_end_label = ctx.block_label(cold_end);
            ctx.block()
                .phi(DOUBLE, &[(&result, &hot_label), (&value, &cold_end_label)])
        } else {
            let call_half = |ctx: &mut FnCtx<'_>| {
                emit_split_call_half(
                    ctx,
                    &lookup,
                    &recv_box,
                    &value,
                    &lowered_args,
                    property,
                    call_byte_offset,
                    &method_id,
                )
            };
            match &numeric {
                Some((accessor, plain)) => {
                    let builtin = ctx.new_block("bufnum.plain");
                    let other = ctx.new_block("bufnum.other");
                    let merge = ctx.new_block("bufnum.read_merge");
                    let builtin_l = ctx.block_label(builtin);
                    let other_l = ctx.block_label(other);
                    let merge_l = ctx.block_label(merge);
                    crate::expr::calls::emit_call_location_at(ctx, call_byte_offset);
                    ctx.block().cond_br(plain, &builtin_l, &other_l);
                    ctx.current_block = builtin;
                    let r = accessor.emit_builtin(ctx, &recv_box, &lowered_args);
                    let r_from = ctx.block().label.clone();
                    ctx.block().br(&merge_l);
                    ctx.current_block = other;
                    let o = call_half(ctx);
                    let o_from = ctx.block().label.clone();
                    ctx.block().br(&merge_l);
                    ctx.current_block = merge;
                    ctx.block().phi(DOUBLE, &[(&r, &r_from), (&o, &o_from)])
                }
                None => call_half(ctx),
            }
        };
        // The rest of the chain (`recv.m?.(a).x`) runs on the live path,
        // with the call's result bound to its temp.
        let r = match continuation {
            Some((id, body)) => crate::rooting::lower_scoped_body(ctx, id, &r, body)?,
            None => r,
        };
        let Some((undef_idx, merge_idx)) = short_blocks else {
            return Ok(r);
        };
        let merge_l = ctx.block_label(merge_idx);
        let call_end = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        ctx.current_block = undef_idx;
        let undef_end = ctx.block().label.clone();
        ctx.block().br(&merge_l);
        ctx.current_block = merge_idx;
        let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
        Ok(ctx
            .block()
            .phi(DOUBLE, &[(&r, &call_end), (&undefined, &undef_end)]))
    })
}

/// `recv.m?.(args)` as the optional-chain lowering builds it:
/// `guard(recv, recv.m) ? undefined : recv.m(args)` with `recv` a repeatable
/// base. Reading `recv.m` twice runs a getter twice (#11910); this lowers it
/// as ONE split method site whose lookup value the guard tests. A computed key
/// and a spread argument list have no such site: the guard's own read is the
/// method the call takes (`lookup_first::try_lower_optional`).
pub(crate) fn try_lower_optional_method_call(
    ctx: &mut FnCtx<'_>,
    condition: &Expr,
    then_expr: &Expr,
    else_expr: &Expr,
) -> Result<Option<String>> {
    let Some((call, continuation)) =
        super::lookup_first::optional_member_call(condition, then_expr, else_expr)
    else {
        return Ok(None);
    };
    if let Some(r) = super::lookup_first::try_lower_optional(ctx, condition, call, continuation)? {
        return Ok(Some(r));
    }
    let Expr::Call {
        callee,
        args,
        byte_offset,
        callee_text,
        ..
    } = call
    else {
        return Ok(None);
    };
    let Expr::PropertyGet {
        object, property, ..
    } = callee.as_ref()
    else {
        return Ok(None);
    };
    if !crate::expr::method_site::method_site_enabled(ctx, property, args.len())
        || crate::lower_call::property_get::patched_proto::guards(ctx, object, property)
    {
        return Ok(None);
    }
    let lanes = crate::codegen::static_constfn::static_method_lanes(ctx, object, property);
    // The call is lowered here, not by the `Call` arm that publishes its text.
    let enclosing = ctx.strings.replace_pending_callee_text(callee_text.clone());
    let result = lower_split_method_call(
        ctx,
        object,
        property,
        args,
        *byte_offset,
        &lanes,
        Some(condition),
        continuation,
    );
    ctx.strings.replace_pending_callee_text(enclosing);
    result.map(Some)
}

pub fn try_lower_native_method_str_dispatch(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    // #5247: capture this call's source byte offset before any argument
    // (possibly a nested call that overwrites the shared pending offset) is
    // lowered, so the dynamic dispatch below can emit `js_set_call_location`
    // with the OUTER call's location right before the throw-capable dispatch.
    let call_byte_offset = ctx.strings.pending_call_offset();
    // -------- PropertyGet method dispatch via js_native_call_method --------
    //
    // For `recv.method(args)` where the static dispatch above didn't fire
    // and the receiver isn't a known class instance, route through the
    // runtime's universal `js_native_call_method` dispatcher. This is the
    // path that catches Map/Set/RegExp methods on plain object fields
    // (e.g. `wrap.m.get(k)` where `wrap: { m: Map }`) — the runtime
    // detects the registry and dispatches to `js_map_get` etc. directly.
    //
    // The signature is `js_native_call_method(obj: f64, name_ptr: ptr,
    // name_len: i64, args_ptr: ptr, args_len: i64) -> f64`. We pass the
    // method name as a raw rodata byte pointer (the StringPool already
    // emits the bytes as `[N+1 x i8]` for every interned string), and
    // materialize the args into a stack `[N x double]` slot.
    if let Expr::PropertyGet {
        object, property, ..
    } = callee
    {
        // MAPMIXED R-KIND-ARM: the facts prove the site's Map arm.
        let map_arm = map_kind_arm_site(ctx, callee, args.len());
        if is_message_port_closure_method(object, property) {
            return Ok(None);
        }
        // Skip when the receiver is a global module access (e.g. `console.log`,
        // `JSON.parse`) — those are handled by the spread/closure paths above
        // or have dedicated lowerings. Skip when the receiver is a known class
        // instance — those have static method dispatch handled earlier.
        //
        // Exception: `Uint8Array`/`Buffer` typed receivers must NOT be skipped.
        // They aren't real classes (no vtable) — the runtime's
        // `js_native_call_method` detects them via `is_registered_buffer` and
        // routes through `dispatch_buffer_method` which handles the full
        // Node-style numeric read/write/swap/indexOf method family.
        //
        // Issue #510: also skip `NativeModuleRef` receivers (e.g. unknown
        // `fs.*` / `crypto.*` calls that fall through their dedicated arms).
        // `NativeModuleRef` lowers to literal `0.0`, which the runtime
        // catch-all would treat as a primitive (`number`) and throw on. Skipping keeps the
        // silent NULL_OBJECT_BYTES fallback: "unsupported native module method" cases
        // returning undefined instead of throwing. (Throwing would be more
        // helpful but requires per-module unimplemented-API detection at the
        // codegen site, tracked as part of the unimplemented-API plan in
        // #463.)
        let class_name_opt = receiver_class_name(ctx, object);
        let is_buffer_class = matches!(
            class_name_opt.as_deref(),
            Some("Uint8Array") | Some("Buffer") | Some("Uint8ClampedArray")
        );
        // Issue #392 followup: when the receiver's static class name is known
        // but the class is NOT in `ctx.classes` (the canonical case is a
        // type-only `import type { Changeset } from "./changeset"` which
        // strips the module from `hir.imports` and produces no entry in
        // `imported_classes` for this consumer module — see
        // crates/perry/src/commands/compile.rs::is_unresolved_name where the
        // class is considered "resolved" because it's in
        // `all_program_type_names`, which short-circuits the
        // `references_interface` full-visibility fallback), the static
        // dispatch tower above can't find a method entry and would fall
        // through to `js_closure_call<N>` against `obj.<method>` read as a
        // closure-valued property — which silently no-ops on Map/Set field
        // mutations like `this.adds.set(k, v)` inside the cross-module
        // method. Route through `js_native_call_method` instead so the
        // runtime's class prototype (built from the class's declaration
        // constant, `class_declarations.rs`) dispatches
        // to the real `perry_method_<modprefix>__<class>__<method>`.
        let class_unknown_to_codegen = class_name_opt
            .as_ref()
            .is_some_and(|n| !ctx.classes.contains_key(n));
        // Well-known `Object.prototype` / `Function.prototype` methods —
        // any user class instance can have them invoked via the
        // prototype chain. Pre-fix the static class-dispatch path
        // skipped `js_native_call_method` entirely when the receiver's
        // class WAS known to codegen, which made `({ k: null }).propertyIsEnumerable("k")`
        // (ramda's `keys.js` IIFE) fall into the closure-call fallback
        // that read `propertyIsEnumerable` as a property value
        // (returning `undefined`) and threw `value is not a function`.
        let is_well_known_proto_method = matches!(
            property.as_str(),
            "hasOwnProperty"
                | "propertyIsEnumerable"
                | "isPrototypeOf"
                | "toLocaleString"
                | "valueOf"
                // Function.prototype operations on a class constructor.
                // ClassRefs are statically known classes, so without this
                // carve-out `C.call/apply/bind(...)` skips runtime method
                // dispatch and falls into the generic property-call path.
                | "call"
                | "apply"
                | "bind"
                // Annex B §B.2.2 Object.prototype accessor helpers — handled
                // by `js_native_call_method`; the static class-dispatch tower
                // would read them as a non-callable property and throw
                // (test262 elements/private-getter-is-not-a-own-property).
                | "__lookupGetter__"
                | "__lookupSetter__"
                | "__defineGetter__"
                | "__defineSetter__"
        );
        // A `class X extends Map | Set` instance's collection methods
        // (`has`/`get`/`set`/`delete`/`clear`/`forEach`/`keys`/`values`/
        // `entries` and the Set composition methods) are NOT class methods —
        // they live on the hidden runtime backing installed by
        // `js_map_set_subclass_init`. The static class-dispatch tower would read
        // them as a non-callable property and throw "value is not a function",
        // so route them through `js_native_call_method` (whose `dispatch_map_set`
        // redirects onto the backing collection). Mirrors the
        // `is_well_known_proto_method` carve-out.
        // Only Map/Set subclasses get a runtime backing installed at `super()`
        // (via `js_map_set_subclass_init`); WeakMap/WeakSet subclasses have NO
        // backing, so leave their method calls on the NORMAL class-dispatch path
        // instead of suppressing it toward a non-existent backing (which would
        // also shadow a user's own override on a WeakMap/WeakSet subclass).
        let is_collection_subclass_method = class_name_opt
            .as_deref()
            .and_then(|n| class_builtin_collection_kind(ctx, n))
            .filter(|kind| matches!(*kind, "Map" | "Set"))
            .is_some_and(|kind| is_collection_method_for_kind(kind, property.as_str()));
        // A `class X extends Array` instance's inherited Array methods
        // (`push`/`map`/`join`/…) are NOT class methods — they live on the
        // runtime's spec-generic array-like engine over the plain `ObjectHeader`
        // instance. The static class-dispatch tower above finds no method entry
        // (Array is not a user class) and returns None, so without this carve-out
        // the call falls into the closure-call fallthrough, which reads the
        // method as a non-callable property and throws "value is not a function".
        // Route it through `js_native_call_method` (whose relaxed plain-object
        // mutator guard + Array-subclass read arm handle it). A user-defined
        // override of the same name resolves earlier via the static tower, so it
        // never reaches here. Mirrors the `is_collection_subclass_method`
        // carve-out for Map/Set subclasses.
        let is_array_subclass_method = class_name_opt
            .as_deref()
            .is_some_and(|n| class_extends_builtin_array(ctx, n))
            && is_array_like_method(property.as_str());
        // A `class X extends URLSearchParams` instance's methods (`get`/`has`/
        // `set`/…) are NOT class methods — they live on the hidden native
        // backing installed by `js_url_search_params_subclass_init` at
        // `super()`. The static class-dispatch tower would read them as a
        // non-callable property and throw "value is not a function", so route
        // them through `js_native_call_method` (whose `dispatch_url_search_params`
        // redirects onto the backing). Mirrors `is_collection_subclass_method`.
        let is_url_search_params_subclass_method = class_name_opt
            .as_deref()
            .is_some_and(|n| crate::type_analysis::class_name_extends_url_search_params(ctx, n))
            && is_url_search_params_method(property.as_str());
        let skip_native = matches!(object.as_ref(), Expr::GlobalGet(_))
            || matches!(object.as_ref(), Expr::NativeModuleRef(_))
            || (class_name_opt.is_some()
                && !is_buffer_class
                && !class_unknown_to_codegen
                && !is_well_known_proto_method
                && !is_collection_subclass_method
                && !is_array_subclass_method
                && !is_url_search_params_subclass_method);
        if !skip_native {
            // Issue #92 fast path: intrinsify Buffer numeric reads
            // (`buf.readInt32BE(off)` etc.) when the receiver is a tracked
            // `const buf = Buffer.alloc(N)` local. Returns Ok(Some(reg)) on
            // success; falls through to the runtime dispatch for all other
            // Buffer methods or untracked receivers.
            // A parameter declaration is only a hint. Its common-cell
            // preheader performs the actual brand/owner admission; it may
            // therefore use the guarded reader even without a stable type
            // proof in this dispatch tower.
            let guarded_buffer_param = matches!(object.as_ref(), Expr::LocalGet(id)
                if ctx.receiver_descriptors.byte_view_param(*id).is_some_and(|access|
                    access.brands == [crate::runtime_abi::GC_TYPE_BUFFER]));
            if is_buffer_class || guarded_buffer_param {
                if let Some(lowered) =
                    try_emit_buffer_equals_intrinsic(ctx, callee, object, property, args)?
                {
                    let materialized = crate::expr::materialize_js_value(
                        ctx,
                        lowered,
                        crate::native_value::MaterializationReason::FunctionAbi,
                    );
                    return Ok(Some(materialized));
                }
                if let Some(lowered) =
                    try_emit_buffer_read_intrinsic(ctx, callee, object, property, args)?
                {
                    let materialized = crate::expr::materialize_js_value(
                        ctx,
                        lowered,
                        crate::native_value::MaterializationReason::FunctionAbi,
                    );
                    return Ok(Some(materialized));
                }
            }
            // #6386 fast path: `dv.getFloat64(off, le)` / `dv.setInt32(off, v)`
            // lowers to one `js_data_view_{get,set}_direct` call instead of
            // the generic dispatch tower. Fires for a statically-typed
            // DataView receiver AND for an unknown-typed receiver (a mutable
            // `var v = new DataView(b)` is widened to Any by the local-type
            // fixpoint) whose method name matches the accessor family — the
            // runtime entry re-validates the receiver against the DataView
            // registry and re-enters `js_native_call_method` otherwise, so a
            // non-DataView receiver that happens to share the method name
            // keeps its generic dispatch semantics (same #5525 guarded-
            // fast-path shape as typed-array index access).
            if matches!(class_name_opt.as_deref(), Some("DataView") | None) {
                if let Some(reg) = crate::try_lower!(
                    ctx,
                    super::dataview_intrinsic::try_emit_data_view_accessor(
                        ctx,
                        callee,
                        object,
                        property,
                        args,
                        call_byte_offset,
                    )
                )? {
                    return Ok(Some(reg));
                }
            }
            // #7154: `recv.m(f())` evaluates the receiver first and the
            // arguments second — spec order, and codegen follows it. That left
            // the receiver in a bare SSA register while every argument was
            // lowered, and an argument that allocates reaches a back-edge poll
            // and an evacuating minor. The minor RELOCATES the receiver: the
            // location it was read from (a closure capture cell, a shadow slot,
            // a module global) is a root and gets rewritten, but the register is
            // not a root and keeps naming from-space. The dispatch below then
            // resolves the method against abandoned memory and throws
            // `TypeError: value is not a function`.
            //
            // This is the site that kept `sfw-registry --help` red under
            // `PERRY_GC_MOVING_LOOP_POLLS=1` after #7192. zod's
            // `classic/schemas.ts:301` builds
            // `inst.regex = (...args) => inst.check(checks.regex(...args))`;
            // `inst` is read out of the arrow's capture cell, held across
            // `checks.regex(...args)` (a real user call, so it polls), and then
            // used as the receiver of `.check`.
            //
            // Same shape, same fix as #7192's property/element STORE receiver:
            // a temp root, not a re-lower. Re-lowering `object` would observe an
            // assignment made by an argument, which is a miscompile rather than
            // a rooting fix. Each argument is likewise rooted before the NEXT
            // one is lowered, so an earlier argument cannot go stale across a
            // later one.
            //
            // One re-read point serves this arm — everything the group protects
            // is consumed by the single dispatch below it — so this is the
            // plain `with_operands_rooted` form rather than the multi-stage one
            // its `lower_dynamic_closure_call` sibling needs. The per-operand
            // window it derives (`the operands after this one`) is exactly the
            // hand-computed `any_arg_collects` / `arg_collects[i + 1..]` pair it
            // replaces.
            let operand_exprs: Vec<&Expr> = std::iter::once(object.as_ref())
                .chain(args.iter())
                .collect();
            // Step 5C: completed shapes of the receiver's candidate class whose
            // ConstFn lane names this method's body (compile-time facts; the
            // emitted shape compare is the proof).
            let lanes = crate::codegen::static_constfn::static_method_lanes(ctx, object, property);
            // `f.call(..)` / `f.apply(..)` the facts prove read the realm's
            // own member: no lookup, the intrinsic's semantics on `f`.
            if let Some(r) =
                crate::expr::method_site::try_lower_proven_function_member_call(ctx, callee, args)?
            {
                return Ok(Some(r));
            }
            // `f.call(..)` / `f.apply(..)` whose arguments cannot observe the
            // member read: one fused runtime call reads it and calls it.
            if crate::expr::method_site::is_function_member_key(property)
                && !crate::expr::method_site::args_may_observe_lookup(ctx, args)
                && !crate::expr::method_site::apply_forwards_arguments(ctx, property, args)
                && crate::expr::method_site::method_site_enabled(ctx, property, args.len())
            {
                return crate::expr::method_site::lower_fused_function_member_call(
                    ctx,
                    object,
                    property,
                    args,
                    call_byte_offset,
                )
                .map(Some);
            }
            // #11910: arguments that can run code see the method read first.
            // `call`/`apply` whose arguments can run code read their member
            // before them and call the value read.
            if (crate::expr::method_site::args_may_observe_lookup(ctx, args)
                || crate::expr::method_site::is_function_member_key(property))
                && crate::expr::method_site::method_site_enabled(ctx, property, args.len())
            {
                // Taken by the split call before it lowers anything.
                ctx.map_kind_arm = map_arm;
                return lower_split_method_call(
                    ctx,
                    object,
                    property,
                    args,
                    call_byte_offset,
                    &lanes,
                    None,
                    None,
                )
                .map(Some);
            }
            return with_operands_rooted(ctx, &operand_exprs, |ctx, rereads| {
                let recv_box = rereads[0].clone();
                let lowered_args: Vec<String> = rereads[1..].to_vec();
                // §3.6: the method of a create family's object through its
                // chain's carried layouts (taken by the method site).
                let holder =
                    crate::layout_desc::create_families::holder_read(ctx, object, property);
                let saved = std::mem::replace(&mut ctx.create_families.method_holder, holder);
                let direct = super::buffer_numeric::Accessor::of(property, args)
                    .map(|accessor| accessor.emit_direct(ctx, &recv_box, &lowered_args));
                ctx.map_kind_arm = map_arm;
                let result = emit_native_method_str_dispatch_lanes(
                    ctx,
                    property,
                    call_byte_offset,
                    &recv_box,
                    &lowered_args,
                    &lanes,
                );
                ctx.map_kind_arm = false;
                let result = match direct {
                    Some(direct) => direct.join(ctx, &result),
                    None => result,
                };
                ctx.create_families.method_holder = saved;
                // The group is released AFTER the dispatch, not before: the
                // dispatcher allocates while it reads these values. That is the
                // combinator's own contract now, not a line a future edit can move.
                Ok(Some(result))
            });
        }
    }
    Ok(None)
}

/// MAPMIXED R-KIND-ARM: does the named call `callee(argc args)` carry
/// `SITE_DIRECT_MAP_ARM` (wpfacts `certify`)? Facts off: no.
fn map_kind_arm_site(ctx: &FnCtx<'_>, callee: &Expr, argc: usize) -> bool {
    use perry_hir::folded_call::{SITE_DIRECT_MAP_ARM, Site, direct_map_call};
    let Expr::PropertyGet {
        property,
        byte_offset,
        ..
    } = callee
    else {
        return false;
    };
    !ctx.wpfacts_off
        && direct_map_call(callee, argc)
        && ctx
            .wpfacts
            .method_sites
            .get(&(Site::Callee(*byte_offset), property.clone()))
            .is_some_and(|flags| flags & SITE_DIRECT_MAP_ARM != 0)
}

fn is_message_port_closure_method(object: &Expr, property: &str) -> bool {
    if !matches!(
        property,
        "postMessage"
            | "on"
            | "addListener"
            | "once"
            | "off"
            | "removeListener"
            | "addEventListener"
            | "removeEventListener"
            | "close"
            | "start"
            | "ref"
            | "unref"
            | "hasRef"
    ) {
        return false;
    }

    matches!(
        object,
        Expr::PropertyGet { property: port, .. } if matches!(port.as_str(), "port1" | "port2")
    )
}

/// `C.prop(args)` where `prop` names a static ACCESSOR (`static get prop()`)
/// anywhere on `cls_name`'s chain is NOT a static-method dispatch: it must READ
/// the accessor (running the getter, which yields a function) and CALL that
/// function with `args`. We emit that value-call via the closure-callee
/// fallthrough — which lowers the callee `PropertyGet{<class>, prop}` (invoking
/// the getter with `this` bound to the class) and dispatches the result through
/// `js_closure_call` — instead of letting a downstream by-name dispatcher
/// (`js_native_call_method` / `js_class_static_method_call`) silently drop the
/// call (those miss because the name lives in CLASS_STATIC_ACCESSORS, not
/// CLASS_STATIC_METHODS). Returns `None` when `prop` is not a static accessor on
/// the chain. Refs test262 language/arguments-object cls-*-static-* getter calls.
//
/// Returns WHICH builtin collection the class ultimately extends — i.e. a
/// source-compiled `class X extends Map {}` (instances get a hidden Map/Set
/// backing at `super()` via `js_map_set_subclass_init` and their collection
/// methods dispatch through the runtime, not the class vtable). The result is
/// (`"Map"`/`"Set"`/`"WeakMap"`/`"WeakSet"`), or `None`. Method routing is
/// kind-specific: `class M extends Map`
/// calling `.add()`/`.union()` (Set methods) must NOT be forced through the Map
/// backing (which returns `undefined`) — it should fall through to the normal
/// missing-method / user-method path.
pub fn class_builtin_collection_kind(ctx: &FnCtx<'_>, cls_name: &str) -> Option<&'static str> {
    fn normalize(name: &str) -> Option<&'static str> {
        match name {
            "Map" => Some("Map"),
            "Set" => Some("Set"),
            "WeakMap" => Some("WeakMap"),
            "WeakSet" => Some("WeakSet"),
            _ => None,
        }
    }
    let mut cur = Some(cls_name.to_string());
    let mut depth = 0usize;
    while let Some(c) = cur {
        if depth > 32 {
            break;
        }
        let Some(ci) = ctx.classes.get(&c) else {
            // The chain reached a name codegen doesn't track — it may be the
            // builtin `Map`/`Set` heritage itself.
            return normalize(c.as_str());
        };
        if let Some(parent) = ci.extends_name.as_deref() {
            if let Some(kind) = normalize(parent) {
                return Some(kind);
            }
        }
        cur = ci.extends_name.clone();
        depth += 1;
    }
    None
}

/// True when `method` is a backing-store collection method for `kind` (the
/// builtin a class extends). Map/WeakMap-only vs Set/WeakSet-only methods are
/// kept distinct so `class M extends Map` calling a Set method (`.add`,
/// `.union`, …) is NOT mis-routed onto the Map backing.
fn is_collection_method_for_kind(kind: &str, method: &str) -> bool {
    let shared = matches!(method, "has" | "delete" | "clear" | "forEach");
    match kind {
        "Map" => shared || matches!(method, "get" | "set" | "keys" | "values" | "entries"),
        "WeakMap" => matches!(method, "has" | "get" | "set" | "delete"),
        "Set" => shared || matches!(method, "add" | "keys" | "values" | "entries"),
        "WeakSet" => matches!(method, "has" | "add" | "delete"),
        _ => false,
    }
}

/// True when `cls_name` is a user class that (transitively) extends the builtin
/// `Array` — `class Stack extends Array`, `class B extends Stack`, … The chain
/// walk mirrors [`class_builtin_collection_kind`]: any ancestor whose
/// `extends_name` is `Array` (or `ReadonlyArray`) marks the class as an Array
/// subclass. `Array` itself is not a user class (never in `ctx.classes`), so the
/// heritage is detected by name at the end of the chain.
pub fn class_extends_builtin_array(ctx: &FnCtx<'_>, cls_name: &str) -> bool {
    fn is_array_name(name: &str) -> bool {
        matches!(name, "Array" | "ReadonlyArray")
    }
    // A receiver whose static type IS `Array` is a real array, not a subclass —
    // it has its own array-method lowering and must not be treated here.
    if is_array_name(cls_name) {
        return false;
    }
    let mut cur = Some(cls_name.to_string());
    let mut depth = 0usize;
    while let Some(c) = cur {
        if depth > 32 {
            break;
        }
        let Some(ci) = ctx.classes.get(&c) else {
            // Reached a name codegen doesn't track — it may be the builtin
            // `Array` heritage itself.
            return is_array_name(c.as_str());
        };
        if let Some(parent) = ci.extends_name.as_deref() {
            if is_array_name(parent) {
                return true;
            }
        }
        cur = ci.extends_name.clone();
        depth += 1;
    }
    false
}

/// The `URLSearchParams.prototype` methods handled by the runtime's
/// `dispatch_url_search_params` over a subclass instance's hidden native
/// backing. A name outside this set stays on the normal class-dispatch path (a
/// genuine user override already resolved earlier). `size` is a getter, not a
/// method, so it is intentionally absent.
fn is_url_search_params_method(method: &str) -> bool {
    matches!(
        method,
        "get"
            | "getAll"
            | "has"
            | "set"
            | "append"
            | "delete"
            | "toString"
            | "entries"
            | "keys"
            | "values"
            | "forEach"
            | "sort"
    )
}

/// The inherited `Array.prototype` methods the runtime's spec-generic array-like
/// engine handles for a `class X extends Array` instance (union of the mutator
/// and read dispatch families in `perry-runtime`'s `array::generic`). A method
/// name outside this set is left on the normal class-dispatch path (a genuine
/// user method already resolved earlier; anything else keeps its prior behavior).
fn is_array_like_method(method: &str) -> bool {
    matches!(
        method,
        // mutators (try_object_arraylike_mutator / run_object_mutator)
        "push"
            | "pop"
            | "shift"
            | "unshift"
            | "reverse"
            | "splice"
            | "sort"
            | "concat"
            // reads (dispatch_arraylike_read_method)
            | "forEach"
            | "map"
            | "filter"
            | "some"
            | "every"
            | "find"
            | "findIndex"
            | "findLast"
            | "findLastIndex"
            | "reduce"
            | "reduceRight"
            | "indexOf"
            | "lastIndexOf"
            | "includes"
            | "at"
            | "join"
            | "slice"
    )
}

pub fn try_lower_class_static_accessor_call(
    ctx: &mut FnCtx<'_>,
    cls_name: &str,
    property: &str,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    let mut cur = Some(cls_name.to_string());
    while let Some(c) = cur {
        let Some(ci) = ctx.classes.get(&c) else {
            break;
        };
        if ci.static_accessor_names.iter().any(|n| n == property) {
            return try_lower_closure_call_fallthrough(ctx, callee, args);
        }
        cur = ci.extends_name.clone();
    }
    Ok(None)
}

/// A method-call receiver that must be lowered exactly once because
/// re-evaluating it would re-run side effects (or re-construct a fresh
/// value). The closure-call fallthrough otherwise lowers the receiver
/// twice — once for the `this` binding and once inside the full callee
/// PropertyGet — which double-runs these.
fn receiver_must_eval_once(e: &Expr) -> bool {
    matches!(
        e,
        Expr::Call { .. }
            | Expr::RegionCall { .. }
            | Expr::CallSpread { .. }
            | Expr::NativeMethodCall { .. }
            | Expr::StaticMethodCall { .. }
            | Expr::New { .. }
            | Expr::NewDynamic { .. }
            | Expr::Await(_, _)
    )
}

pub fn try_lower_closure_call_fallthrough(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    // Fallthrough: assume the callee evaluates to a closure value at
    // runtime and dispatch through `js_closure_call<N>`. This catches:
    //   - LocalGet of an `: any`-typed local that the static check missed
    //   - Nested calls like `curry(1)(2)(3)` where the callee is itself
    //     a Call returning a function
    //   - PropertyGet on a class instance whose property is a closure
    //
    // The runtime checks the closure header on its own — if the value
    // isn't actually a closure, js_closure_call<N> handles the error.
    // Issue #519: when the callee shape is `recv.method(args)` (a
    // PropertyGet) — i.e. a method-style invocation — pass the receiver as
    // the body's `this` (`js_closure_call{N}(closure, this, ..)`). Without it, hono's
    // `RegExpRouter.match = match` (where `match` is an imported function
    // declaration whose body does `this.buildAllMatchers()`) sees
    // `this = undefined` and TypeErrors out at the first chained method call.
    //
    // We evaluate `object` once into a fresh slot so that
    // (a) it's only side-effect-evaluated once, and
    // (b) the lowered `callee` (which re-reads `object` to get the
    //     property) and the receiver passed as `this` are the same
    //     value.
    //
    // The `this`-binding / closure-unbox setup below is arity-independent;
    // only the final dispatch differs. Arities 0..=16 use the per-arity
    // `js_closure_call{N}` register helpers (fast path); arities > 16 (no
    // `js_closure_call17`+ exists) marshal the args through a stack buffer
    // and dispatch via `js_closure_call_array`. Refs #3527 (qs's recursive
    // `stringify` self-calls with 18 args).
    // When the receiver is itself side-effecting (a call / construct /
    // await — e.g. a chained `C.staticMethod(g()).next()`), it MUST be
    // evaluated exactly once. The straightforward shape below lowers
    // `object` for the `this` binding AND lowers the full `callee`
    // PropertyGet for the closure value, which re-lowers `object` and so
    // re-runs its side effects. That double-stepped `g()` in test262
    // `language/{statements,expressions}/class/dstr/async-gen-meth-static-*`
    // (`C.method(g()).next()`). For a side-effecting receiver, evaluate it
    // once here and read the method off that value directly.
    //
    // #5247: capture this call's source byte offset NOW, before the receiver
    // and arguments are lowered (a nested call in either would overwrite the
    // shared pending offset). The `js_closure_unbox_callee_checked` dispatch
    // below throws `TypeError: value is not a function` for a non-callable
    // callee (`const f: any = 5; f()`, nanoid/yup's failure shape), and that
    // throw renders `CURRENT_CALL_LOCATION` via `make_stack`. Replaying the
    // offset as `js_set_call_location` right before the dispatch gives the
    // throw an `at <file>:<line>` frame under `--debug-symbols`. `0` (and the
    // default build) → no emission, unchanged `<anonymous>` frame.
    let call_byte_offset = ctx.strings.pending_call_offset();

    // #7154: this lowering protects THREE classes of GC value that would otherwise sit in
    // bare SSA registers across work that can collect, and a bare register is not a GC
    // root. Under `PERRY_GC_MOVING_LOOP_POLLS=1` a back-edge poll inside any of
    // that work runs an evacuating minor: each value SURVIVES (the capture
    // cell, shadow slot or module global it was read from is a root) and
    // therefore MOVES, the collector rewrites that location, and the register
    // keeps naming from-space.
    //
    //   * the CALLEE, held across the whole argument list. The checked unbox
    //     then masks a pre-move address and `js_closure_callN` reads a closure
    //     header out of abandoned memory — `TypeError: value is not a
    //     function`.
    //   * the `this` RECEIVER, held across the read of the callee off it AND
    //     the argument list. The sibling `js_native_call_method_by_id` dispatch roots the
    //     same operand (#7206).
    //   * each already-lowered ARGUMENT, held across the arguments that follow
    //     it and across the rebind unbox below.
    //
    // The three windows are NOT the same, which is why they are computed
    // separately rather than protected as one block:
    //
    //   receiver | the callee read + every argument
    //   callee   | every argument
    //   argument | the arguments after it + the rebind unbox
    //
    // The rebind unbox is a collection point that only exists on the
    // member-shaped path: `js_closure_unbox_callee_checked_rebind` calls
    // `clone_closure_rebind_this`, which allocates a fresh closure
    // (`closure/dynamic_props.rs:1040`) when the callee captures `this`. It
    // sits BELOW the last argument and ABOVE `js_closure_callN`, so the
    // arguments are re-read after it, not before — see
    // `RootedOperands::reread_one`. The receiverless path takes
    // `js_closure_unbox_callee_checked`, which is a tag check and a mask and
    // allocates nothing.
    //
    // Temp roots, not re-lowering: re-lowering the callee or the receiver would
    // observe an assignment made by an argument, which is a miscompile rather
    // than a rooting fix.
    //
    // This lowering consumes the group in TWO instructions with an allocating step between
    // them, so it needs a re-read at two points, and every `with_operands_rooted*` form has
    // exactly one. The scope belongs to `with_rooted_group`; the body is a
    // separate function only so that owning the release costs a wrapper rather
    // than a 260-line reindentation.
    with_rooted_group(ctx, args.len() + 2, |ctx, group| {
        lower_closure_call_rooted(ctx, group, callee, args, call_byte_offset, None)
    })
}

/// [`try_lower_closure_call_fallthrough`] of a member read off a module's
/// namespace object by `member`.
pub(super) fn lower_namespace_member_call(
    ctx: &mut FnCtx<'_>,
    member: &super::written_member::NamespaceMember<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    let offset = ctx.strings.pending_call_offset();
    with_rooted_group(ctx, args.len() + 2, |ctx, group| {
        lower_closure_call_rooted(ctx, group, callee, args, offset, Some(member))
    })
}

/// The rooted body of [`try_lower_closure_call_fallthrough`].
///
/// Everything it protects lives in `group`, which its caller releases on every
/// path out — including this function's `?`.
fn lower_closure_call_rooted<'a>(
    ctx: &mut FnCtx<'_>,
    group: &mut crate::rooting::RootedGroup<'a>,
    callee: &'a Expr,
    args: &'a [Expr],
    call_byte_offset: u32,
    member: Option<&super::written_member::NamespaceMember<'_>>,
) -> Result<Option<String>> {
    let arg_collects: Vec<bool> = args.iter().map(|a| operand_may_collect(ctx, a)).collect();
    let any_arg_collects = arg_collects.iter().any(|&c| c);
    // Reading the callee off the receiver: a by-name property get walks a
    // prototype chain and can run an accessor, so it is a collection point in
    // the receiver's window (and only in the receiver's).
    let callee_read_collects = member.is_some() || operand_may_collect(ctx, callee);

    // Operands are recorded in the order their values are produced — receiver,
    // callee, then arguments — because the group roots each one BEFORE the next
    // is lowered. Rooting a finished list afterwards is worse than doing
    // nothing: by then an earlier operand may already have been swept and the
    // push publishes a dangling pointer into a slot the collector scans.
    let private = crate::expr::private_field_site::private_callee(ctx, callee);
    let prelowered_recv: Option<(String, String)> =
        if let Expr::PropertyGet {
            object, property, ..
        } = callee
        {
            if let Some(private) = &private {
                Some((lower_expr(ctx, private.receiver())?, property.clone()))
            } else if member.is_some() || receiver_must_eval_once(object.as_ref()) {
                Some((lower_expr(ctx, object)?, property.clone()))
            } else {
                None
            }
        } else {
            None
        };

    // The receiver expression, when this call binds one. Skip the
    // method-binding when the receiver is a global, namespace import, or
    // NativeModuleRef — those aren't user objects and shouldn't influence
    // `this`. (`receiver_must_eval_once` never matches those forms, so the
    // prelowered arm cannot disagree with this test.)
    let method_recv_expr: Option<&Expr> = match callee {
        Expr::PropertyGet { object, .. } => {
            if prelowered_recv.is_some() {
                Some(object.as_ref())
            } else if matches!(
                object.as_ref(),
                Expr::GlobalGet(_) | Expr::NativeModuleRef(_) | Expr::ExternFuncRef { .. }
            ) {
                None
            } else {
                Some(object.as_ref())
            }
        }
        _ => None,
    };

    let method_recv: Option<String> = match method_recv_expr {
        Some(obj_expr) => {
            let v = match prelowered_recv {
                Some((ref obj_v, _)) => obj_v.clone(),
                None => lower_expr(ctx, obj_expr)?,
            };
            // Rooted here, before the callee read below: nothing has collected
            // between the lowering above and this push. `adopt` rather than
            // `lower`, because the prelowered arm produced this value itself
            // and the receiver must be evaluated exactly once.
            group.adopt(ctx, obj_expr, &v, callee_read_collects || any_arg_collects);
            Some(v)
        }
        None => None,
    };
    let recv_slot = method_recv.as_ref().map(|_| 0usize);
    let callee_slot = if recv_slot.is_some() { 1 } else { 0 };

    let recv_box = if let (Some(private), Some((obj_v, _))) = (&private, &prelowered_recv) {
        private.read(ctx, obj_v)?
    } else if let (Some(member), Some((obj_v, _))) = (member, &prelowered_recv) {
        // A getter or a nullish receiver throws from the read.
        crate::expr::calls::emit_call_location_at(ctx, call_byte_offset);
        member.emit(ctx, obj_v)
    } else if let Some((ref obj_v, ref property)) = prelowered_recv {
        // Read `property` off the once-lowered receiver value via the
        // generic by-name getter (walks the prototype chain, so
        // `gen.next` etc. resolve). Mirrors the dynamic by-name read in
        // `expr::property_get::lower`.
        let key_idx = ctx.strings.intern(property);
        let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
        let blk = ctx.block();
        let obj_bits = blk.bitcast_double_to_i64(obj_v);
        let key_box = blk.load(DOUBLE, &key_handle_global);
        let key_bits = blk.bitcast_double_to_i64(&key_box);
        let key_handle = blk.and(I64, &key_bits, POINTER_MASK_I64);
        // The receiver is any value: a Number whose top 16 bits are clear
        // must not reach the handle entry, which reads it as a raw pointer.
        crate::expr::index_get::named_get_on_unproven_receiver(
            ctx,
            &obj_bits,
            &key_handle,
            "0",
            |ctx| {
                ctx.block().call(
                    DOUBLE,
                    "js_object_get_field_by_name_f64",
                    &[(I64, &obj_bits), (I64, &key_handle)],
                )
            },
        )
    } else {
        lower_expr(ctx, callee)?
    };
    // `adopt`: on the prelowered arm the callee's value is the hand-emitted
    // by-name read above, not `lower_expr(callee)`.
    group.adopt(ctx, callee, &recv_box, any_arg_collects);

    // The rebind unbox allocates (see the header above), and it sits between
    // the last argument and `js_closure_callN`, so every argument's window
    // includes it. Receiverless calls take the non-allocating unbox and keep
    // their old IR.
    let rebind_allocates = method_recv.is_some();
    for (i, a) in args.iter().enumerate() {
        let collects = rebind_allocates || arg_collects[i + 1..].iter().any(|&c| c);
        group.lower(ctx, a, collects)?;
    }

    // Re-read the receiver and the callee HERE: below every argument, above the
    // unbox that consumes them. Mandatory, not defensive — the temp-root slot
    // is a MUTABLE root, so an evacuating cycle rewrites it and the register
    // pushed beforehand is stale.
    let method_recv: Option<String> = match recv_slot {
        Some(i) => Some(group.reread(ctx, i)?),
        None => None,
    };
    let recv_box = group.reread(ctx, callee_slot)?;

    // #5247: record the source location right before the throw-capable
    // dispatch — after the receiver/args are lowered, so a nested-call
    // argument's location no longer shadows this one. Applies to both arity
    // branches below (the checked unbox throws in either). No-op default build.
    crate::expr::calls::emit_call_location_at(ctx, call_byte_offset);

    // #5504: tag-check the callee before masking to a closure pointer.
    // A non-callable value (number/string/bool/null/undefined) whose
    // low-48 bits form an in-range address would otherwise be handed to
    // `js_closure_callN` as a wild `*const ClosureHeader` and SIGSEGV on
    // the header read. The checked unbox throws `TypeError: value is not
    // a function` for any non-`POINTER_TAG` value.
    // #6475: a member-shaped call (`o.m(args)`) must rebind an
    // object-literal method's baked `this` capture slot to the receiver —
    // the slot wins over the `this` parameter passed below, so a method
    // inherited via `Object.setPrototypeOf(obj, proto)` otherwise runs
    // with `this` bound to the proto literal (effect's Pipeable
    // `TagClass.pipe(...)` composed against the wrong `this` and
    // HttpApiBuilder.group returned a curried function instead of a
    // Layer). The rebind variant is a no-op for closures that don't
    // capture `this`, so plain functions and arrows are untouched;
    // receiverless calls keep the plain checked unbox.
    //
    // #7154: this is also the collection point that sits between the arguments
    // and the dispatch. `clone_closure_rebind_this` ALLOCATES a replacement
    // closure when the callee captures `this`, so the arguments are re-read
    // below it — hoisting the unbox above the argument list instead is not an
    // option, because its throw is observable and the spec evaluates arguments
    // before it.
    let closure_handle = match method_recv {
        Some(ref this_val) => {
            let text = ctx.strings.pending_callee_text_operand();
            if text == "null" {
                ctx.block().call(
                    I64,
                    "js_closure_unbox_callee_checked_rebind",
                    &[(DOUBLE, &recv_box), (DOUBLE, this_val)],
                )
            } else {
                ctx.block().call(
                    I64,
                    "js_closure_unbox_callee_checked_rebind_text",
                    &[(DOUBLE, &recv_box), (DOUBLE, this_val), (PTR, &text)],
                )
            }
        }
        // S2: the POINTER_TAG hit is inline; only a non-callable value calls
        // (and throws from) the checked unbox. See `ic_fast_split.rs`.
        None => crate::expr::ic_fast_split::emit_checked_callee_unbox(ctx, &recv_box),
    };

    // Re-read the arguments BELOW the unbox. `closure_handle` itself is a raw
    // pointer in a register, but nothing between here and the dispatch can
    // collect, so it needs no protection of its own.
    let arg_base = callee_slot + 1;
    let mut lowered_args: Vec<String> = Vec::with_capacity(args.len());
    for i in 0..args.len() {
        lowered_args.push(group.reread(ctx, arg_base + i)?);
    }

    let result = if recv_slot.is_some() {
        // A member-shaped call binds its receiver: re-read it from its root
        // below the (allocating) rebind unbox and pass it as the body's
        // `this`.
        let this_val = group.reread(ctx, 0)?;
        let this_bits = ctx.block().bitcast_double_to_i64(&this_val);
        super::emit_closure_handle_call_this(ctx, &closure_handle, &this_bits, &lowered_args)
    } else {
        // A plain call: `js_closure_call{N}` hands the body `undefined`
        // (OrdinaryCallBindThis; a sloppy body coerces it itself).
        // #3527: > 16 args marshal into an entry-block `[N x double]` buffer and
        // dispatch through the variadic `js_closure_call_array`.
        //
        // #7154: the stores happen below the unbox now. A stack buffer is not a
        // GC root, so filling it above an allocating rebind would freeze
        // pre-move addresses into it — the same staleness one indirection
        // further out. The stores have no observable effect, so moving them
        // below the throw-capable unbox changes nothing else.
        let text = ctx.strings.pending_callee_text_operand();
        super::emit_closure_handle_call_named(ctx, &closure_handle, &lowered_args, &text)
    };

    // The group is released by `with_rooted_group` AFTER this returns, which is
    // after the dispatch — the dispatcher allocates while it reads these values.
    Ok(Some(result))
}
