//! A call whose direct entry reads the member after the arguments, when an
//! argument calls code: the member is read first (ECMA-262 13.3.6.1), and the
//! direct entry keeps every receiver whose member is the builtin.

use anyhow::Result;
use perry_hir::Expr;

use super::emit_lookup_first;
use crate::expr::{FnCtx, lower_expr};
use crate::rooting::{Repr, any_operand_may_collect, open_rooted_group};
use crate::types::{DOUBLE, I1, I8, I32};

/// `object.property(args)` of a source call.
#[derive(Clone, Copy)]
pub(crate) struct Call<'a> {
    pub(crate) object: &'a Expr,
    pub(crate) property: &'a str,
    pub(crate) args: &'a [Expr],
    pub(crate) byte_offset: u32,
}

/// Does the direct entry need its member `property` read before the arguments?
/// An argument that calls code or stores to such a member can replace it.
/// Creating a callback runs none of its code.
pub(crate) fn needed(ctx: &FnCtx<'_>, property: &str, args: &[Expr]) -> bool {
    args.iter().any(|arg| {
        crate::expr::method_site::may_run_user_code(ctx, arg)
            && (crate::collectors::expr_contains_call(arg) || stores_member(arg, property))
    })
}

/// Does `e` itself store to a member that may be named `property`?
fn stores_member(e: &Expr, property: &str) -> bool {
    let mut found = match e {
        Expr::PropertySet { property: name, .. } => name == property,
        Expr::IndexSet { .. } => true,
        Expr::Closure { .. } => return false,
        _ => false,
    };
    perry_hir::walker::walk_expr_children(e, &mut |child| found |= stores_member(child, property));
    found
}

/// Does the chain of `class` end at a built-in whose instances are no ordinary
/// objects: a collection, a date, an array, a buffer or a view?
pub(super) fn extends_builtin_cell(ctx: &FnCtx<'_>, class: &str) -> bool {
    let mut name = class;
    for _ in 0..=ctx.classes.len() {
        match ctx.classes.get(name).map(|c| c.extends_name.as_deref()) {
            Some(Some(parent)) => name = parent,
            Some(None) => return false,
            None => break,
        }
    }
    name == "DataView"
        || perry_hir::ir::typed_array_kind_for_name(name).is_some()
        || matches!(
            name,
            "Array" | "Map" | "Set" | "WeakMap" | "WeakSet" | "Date" | "Buffer"
        )
}

/// `i1`: `recv` is a cell of the GC type `kind`, no array, and its member is the
/// builtin: no such cell holds a named property or a `[[Prototype]]` of its
/// own, and every builtin prototype is as it was born.
pub(crate) fn emit_unnamed_cell(ctx: &mut FnCtx<'_>, recv: &str, kind: u8) -> String {
    use crate::expr::receiver_range::{emit_field_ptr, emit_fused_receiver_test};
    let blk = ctx.block();
    let installed = blk.load_atomic_monotonic(I32, "@PERRY_OWN_NAMED_PROP_INSTALLED", 4);
    let unnamed = blk.icmp_eq(I32, &installed, "0");
    let bits = blk.bitcast_double_to_i64(recv);
    let fused = emit_fused_receiver_test(blk, &bits);
    let ask = blk.and(I1, &fused.is_object_pointer, &unnamed);
    let kind_idx = ctx.new_block("readfirst.kind");
    let join_idx = ctx.new_block("readfirst.unwritten");
    let kind_l = ctx.block_label(kind_idx);
    let join_l = ctx.block_label(join_idx);
    let start = ctx.block().label.clone();
    ctx.block().cond_br(&ask, &kind_l, &join_l);
    ctx.current_block = kind_idx;
    let blk = ctx.block();
    let kind_ptr = emit_field_ptr(blk, &fused.biased, -8);
    let found = blk.load(I8, &kind_ptr);
    let same = blk.icmp_eq(I8, &found, &kind.to_string());
    blk.br(&join_l);
    ctx.current_block = join_idx;
    ctx.block()
        .phi(I1, &[("false", start.as_str()), (&same, &kind_l)])
}

/// `i1`: `skip` holds, or `recv` is an array that owns no named property and
/// inherits from `Array.prototype`, which is as it was born.
pub(super) fn emit_or_builtin_array(ctx: &mut FnCtx<'_>, recv: &str, skip: Option<&str>) -> String {
    use crate::builtin_proto::{BuiltinProto, emit_patched_test};
    let [ask_idx, header_idx, join_idx] =
        ["readfirst.ask", "readfirst.array", "readfirst.array_join"]
            .map(|name| ctx.new_block(name));
    let [ask_l, header_l, join_l] = [ask_idx, header_idx, join_idx].map(|idx| ctx.block_label(idx));
    let skip = skip.unwrap_or("false");
    let start = ctx.block().label.clone();
    ctx.block().cond_br(skip, &join_l, &ask_l);
    ctx.current_block = ask_idx;
    let patched = emit_patched_test(ctx, BuiltinProto::Array);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(recv);
    let fused = crate::expr::receiver_range::emit_fused_receiver_test(blk, &bits);
    let pristine = blk.xor(I1, &patched, "true");
    let ask = blk.and(I1, &fused.is_object_pointer, &pristine);
    let asked = blk.label.clone();
    blk.cond_br(&ask, &header_l, &join_l);
    ctx.current_block = header_idx;
    let blk = ctx.block();
    let requires_get = super::own_override_guard::emit_array_requires_get(blk, recv);
    let builtin = blk.xor(I1, &requires_get, "true");
    blk.br(&join_l);
    ctx.current_block = join_idx;
    ctx.block().phi(
        I1,
        &[
            ("true", start.as_str()),
            ("false", asked.as_str()),
            (&builtin, &header_l),
        ],
    )
}

/// `builtin` answers an `i1`, before the arguments: the receiver's member is the
/// builtin, which was read then. `direct`, its entry on the evaluated operands,
/// runs whatever an argument did to the member. Any other member is looked up.
pub(crate) fn lower(
    ctx: &mut FnCtx<'_>,
    Call {
        object,
        property,
        args,
        byte_offset,
    }: Call<'_>,
    builtin: impl FnOnce(&mut FnCtx<'_>, &str) -> String,
    direct: impl FnOnce(&mut FnCtx<'_>, &str, &[String]) -> String,
) -> Result<String> {
    let mut group = open_rooted_group(args.len() + 2);
    let recv = lower_expr(ctx, object)?;
    let rooted_recv = group.adopt_emitted(ctx, Repr::Boxed, &recv, true);
    crate::expr::calls::emit_call_location_at(ctx, byte_offset);
    let is_builtin = builtin(ctx, &recv);
    let looked = emit_lookup_first(ctx, &mut group, property, &recv, args, Some(&is_builtin));
    for (i, arg) in args.iter().enumerate() {
        let collects = any_operand_may_collect(ctx, args[i + 1..].iter());
        group.lower(ctx, arg, collects)?;
    }
    let recv = group.reread_emitted(ctx, rooted_recv);
    let arg_vals = group.reread_all(ctx)?;
    let looked = looked.reread(ctx, &group);

    let direct_idx = ctx.new_block("readfirst.direct");
    let looked_idx = ctx.new_cold_block("readfirst.looked");
    let merge_idx = ctx.new_block("readfirst.merge");
    let direct_l = ctx.block_label(direct_idx);
    let looked_l = ctx.block_label(looked_idx);
    let merge_l = ctx.block_label(merge_idx);
    ctx.block().cond_br(&is_builtin, &direct_l, &looked_l);

    ctx.current_block = direct_idx;
    let direct_v = direct(ctx, &recv, &arg_vals);
    let direct_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = looked_idx;
    let looked_v = looked.call(ctx, property, byte_offset, &recv, &arg_vals);
    let looked_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = merge_idx;
    let value = ctx.block().phi(
        DOUBLE,
        &[(&direct_v, &direct_end), (&looked_v, &looked_end)],
    );
    group.release(ctx);
    Ok(value)
}

/// `i1`: `recv` is a number and `Number.prototype` is as it was born.
pub(crate) fn emit_plain_number(ctx: &mut FnCtx<'_>, recv: &str) -> String {
    use crate::builtin_proto::{BuiltinProto, emit_patched_test};
    let patched = emit_patched_test(ctx, BuiltinProto::Number);
    let blk = ctx.block();
    let number = super::builtin_kind_guard::emit_is_number(blk, recv);
    let pristine = blk.xor(I1, &patched, "true");
    blk.and(I1, &number, &pristine)
}

/// `i1`: `toString` of `recv` is the builtin of a number or of a Buffer.
pub(super) fn emit_builtin_text(ctx: &mut FnCtx<'_>, recv: &str) -> String {
    let number = emit_plain_number(ctx, recv);
    let bytes_idx = ctx.new_block("readfirst.bytes");
    let join_idx = ctx.new_block("readfirst.text_join");
    let bytes_l = ctx.block_label(bytes_idx);
    let join_l = ctx.block_label(join_idx);
    let start = ctx.block().label.clone();
    ctx.block().cond_br(&number, &join_l, &bytes_l);
    ctx.current_block = bytes_idx;
    let blk = ctx.block();
    let plain = blk.call(I32, "js_buffer_numeric_plain", &[(DOUBLE, recv)]);
    let plain = blk.icmp_ne(I32, &plain, "0");
    blk.br(&join_l);
    ctx.current_block = join_idx;
    ctx.block()
        .phi(I1, &[("true", start.as_str()), (&plain, &bytes_l)])
}
