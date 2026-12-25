//! Direct call sites of two builtins whose receiver is a lazily born object:
//! the call answers without the birth while the runtime proves, from
//! structure, that the receiver's `[[Get]]` of the method is the builtin.
//! No fact, flag or cache is consulted; a decline is the ordinary call.
//!
//! - R-PERF-NOW-UNBORN: `performance.now()`, `performance` the unshadowed
//!   declared accessor global (`perry_abi::realm_accessor_global`):
//!
//!   ```text
//!   v = js_performance_now_site(pos, key, memo); v == HOLE -> the ordinary call; else v
//!   ```
//!
//! - R-STDOUT-WRITE-UNBORN: `process.stdout.write(...)` (`Expr::ProcessStdout`,
//!   the singleton every `process.stdout.<m>` site already lowers to). The
//!   callee is read before the arguments (ECMA-262 13.3.6.1) and called after
//!   them; the hole names the builtin `write`:
//!
//!   ```text
//!   f = js_process_stdout_write_callee(); args...; js_process_stdout_write_call(f, args, argc, text)
//!   ```
//!
//!   K-B1 R-STDIO-VALUE-REACH: in a program that cannot hold a stdio stream
//!   as a value (`CompileOptions::process_stdio_unlinked`) no stream and no
//!   stream prototype is ever born, so the read is always the builtin and the
//!   site is the write itself: `args...; js_process_stdout_write_unborn(args, argc)`.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::types::{DOUBLE, I32, I64, PTR};

const TAG_HOLE_I64: &str = "9222246136947933200";

/// One of the two sites, lowered; `None` for every other call.
pub(crate) fn try_lower(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    let Expr::PropertyGet {
        object, property, ..
    } = callee
    else {
        return Ok(None);
    };
    match (object.as_ref(), property.as_str()) {
        (
            Expr::PropertyGet {
                object: global,
                property: name,
                ..
            },
            "now",
        ) if args.is_empty()
            && name == "performance"
            && matches!(global.as_ref(), Expr::GlobalGet(_)) =>
        {
            lower_performance_now(ctx, callee, args)
        }
        // A spread call is `Expr::CallSpread`, never this node.
        (Expr::ProcessStdout, "write") => lower_stdout_write(ctx, args).map(Some),
        _ => Ok(None),
    }
}

/// R-PERF-NOW-UNBORN. The hit is the runtime's answer; the miss is the
/// ordinary call (the accessor read, the method read, the call).
fn lower_performance_now(
    ctx: &mut FnCtx<'_>,
    callee: &Expr,
    args: &[Expr],
) -> Result<Option<String>> {
    // Under a native host the entered realm's global is the host's.
    if cfg!(feature = "native-frontend-host") {
        return Ok(None);
    }
    let Some(position) = perry_abi::realm_accessor_global("performance") else {
        return Ok(None);
    };
    crate::expr::note_site("performance-now-unborn");
    let key_idx = ctx.strings.intern("performance");
    let key_handle_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    // The site's (ShapeId, slot) word for the global's accessor slot, as
    // `layout_read::begin_global_accessor`'s: scalars, not a GC root.
    let site_id = ctx.ic_site_counter;
    ctx.ic_site_counter += 1;
    let prefix = ctx.strings.module_prefix();
    let memo = if prefix.is_empty() {
        format!("perry_gacc_site_{site_id}")
    } else {
        format!("perry_gacc_site_{prefix}__{site_id}")
    };
    let tls = if ctx.program_has_worker || ctx.program_has_thread_agents {
        "thread_local "
    } else {
        ""
    };
    ctx.typed_parse_rodata
        .push(format!("@{memo} = private {tls}global i64 0, align 8"));
    let memo = format!("@{memo}");
    let hit_idx = ctx.new_block("pnow.hit");
    let miss_idx = ctx.new_cold_block("pnow.miss");
    let merge_idx = ctx.new_block("pnow.merge");
    let hit_label = ctx.block_label(hit_idx);
    let miss_label = ctx.block_label(miss_idx);
    let merge_label = ctx.block_label(merge_idx);
    let value = {
        let blk = ctx.block();
        let key_box = blk.load(DOUBLE, &key_handle_global);
        let key_bits = blk.bitcast_double_to_i64(&key_box);
        let value = blk.call(
            DOUBLE,
            "js_performance_now_site",
            &[(I32, &position.to_string()), (I64, &key_bits), (PTR, &memo)],
        );
        let bits = blk.bitcast_double_to_i64(&value);
        let hole = blk.icmp_eq(I64, &bits, TAG_HOLE_I64);
        blk.cond_br(&hole, &miss_label, &hit_label);
        value
    };
    ctx.current_block = hit_idx;
    ctx.block().br(&merge_label);
    ctx.current_block = miss_idx;
    let ordinary = super::lower_call_ordinary(ctx, callee, args)?;
    let miss_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);
    ctx.current_block = merge_idx;
    Ok(Some(ctx.block().phi(
        DOUBLE,
        &[(&value, &hit_label), (&ordinary, &miss_end)],
    )))
}

/// K-B1 R-STDIO-VALUE-REACH: a stdio stream lowered as a value in a program
/// whose reach scan found none (`perry_hir::stdio_reach`) would read an empty
/// `process-stdio` slot. The scan missed a site: a compiler bug, never a
/// silent fallback.
pub(crate) fn require_stdio_reach(ctx: &FnCtx<'_>, what: &str) -> Result<()> {
    if ctx.process_stdio_unlinked.get() {
        anyhow::bail!(
            "{what} reached without stdio reach: the K-B1 stdio reach scan \
             (perry_hir::stdio_reach) missed this site (compiler bug)"
        );
    }
    Ok(())
}

/// K-B1: `process.stdout.write(...)` in a program without stdio reach. The
/// arguments are rooted across each other (an argument can collect).
fn lower_stdout_write_unborn(ctx: &mut FnCtx<'_>, args: &[Expr]) -> Result<String> {
    crate::expr::note_site("stdout-write-fd");
    crate::rooting::with_rooted_group(ctx, args.len(), |ctx, roots| {
        let mut idxs = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            let collects = crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
            idxs.push(roots.lower(ctx, a, collects)?);
        }
        let mut values = Vec::with_capacity(idxs.len());
        for i in idxs {
            values.push(roots.reread(ctx, i)?);
        }
        let (args_ptr, argc) = super::emit_method_args_buffer(ctx, &values);
        Ok(ctx.block().call(
            DOUBLE,
            "js_process_stdout_write_unborn",
            &[(PTR, &args_ptr), (I64, &argc)],
        ))
    })
}

/// R-STDOUT-WRITE-UNBORN. The callee is rooted across the arguments (an
/// argument can collect); the call reads it and the arguments' buffer.
fn lower_stdout_write(ctx: &mut FnCtx<'_>, args: &[Expr]) -> Result<String> {
    if ctx.process_stdio_unlinked.get() {
        return lower_stdout_write_unborn(ctx, args);
    }
    crate::expr::note_site("stdout-write-unborn");
    crate::rooting::with_rooted_group(ctx, 1 + args.len(), |ctx, roots| {
        let callee = ctx
            .block()
            .call(DOUBLE, "js_process_stdout_write_callee", &[]);
        let any_collects = crate::rooting::any_operand_may_collect(ctx, args.iter());
        let callee = roots.adopt_emitted(ctx, crate::rooting::Repr::Boxed, &callee, any_collects);
        let mut idxs = Vec::with_capacity(args.len());
        for (i, a) in args.iter().enumerate() {
            let collects = crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
            idxs.push(roots.lower(ctx, a, collects)?);
        }
        let callee = roots.reread_emitted(ctx, callee);
        let mut values = Vec::with_capacity(idxs.len());
        for i in idxs {
            values.push(roots.reread(ctx, i)?);
        }
        let (args_ptr, argc) = super::emit_method_args_buffer(ctx, &values);
        let text_idx = ctx.strings.intern("process.stdout.write");
        let text = format!("@{}", ctx.strings.entry(text_idx).bytes_global);
        Ok(ctx.block().call(
            DOUBLE,
            "js_process_stdout_write_call",
            &[
                (DOUBLE, &callee),
                (PTR, &args_ptr),
                (I64, &argc),
                (PTR, &text),
            ],
        ))
    })
}

#[cfg(test)]
#[path = "unborn_site_tests.rs"]
mod tests;
