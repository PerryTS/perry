//! `recv.#g` of an instance private getter as a direct call.
//!
//! No code can override, shadow or replace a private getter, so a receiver
//! with the brand of the declaring class runs that class's compiled body. The
//! by-name path finds the same body through the guard's member hint and the
//! accessor table on every read.
//!
//! A hit is the test of `emit_private_site_guard`: the receiver's ShapeId
//! carries the brand, and no other evaluation of the class exists. A miss is
//! the guard and the by-name read, with every check and every throw; the
//! guard keeps the shape it proved in the site word.

use anyhow::Result;
use perry_hir::Expr;

use super::logical_collections::{emit_private_site_cache, emit_private_site_probe};
use super::{FnCtx, emit_string_literal_global};
use crate::types::{DOUBLE, I32, PTR};

/// A getter read whose body this module compiles.
pub(super) struct DirectGetter<'e> {
    pub(super) receiver: &'e Expr,
    class_name: &'e str,
    class_id: u32,
    name: &'e str,
    kind: u8,
    receiver_is_brand_owner: bool,
    body: String,
}

/// `guard` as the read of an instance private getter that a direct call can
/// serve: the declaring class is compiled in this module under the guard's id.
pub(super) fn direct_getter<'e>(ctx: &FnCtx<'_>, guard: &'e Expr) -> Option<DirectGetter<'e>> {
    let Expr::PrivateGuard {
        class_name,
        class_id,
        field_name,
        kind: kind @ (2 | 4),
        op: 0,
        receiver_is_brand_owner,
        object,
    } = guard
    else {
        return None;
    };
    if *class_id == 0 || ctx.class_ids.get(class_name) != Some(class_id) {
        return None;
    }
    let class = ctx.classes.get(class_name)?;
    if class.id != *class_id
        || !class.getters.iter().any(|(name, getter)| {
            name == field_name && !class.static_accessor_fn_ids.contains(&getter.id)
        })
    {
        return None;
    }
    let body = ctx
        .methods
        .get(&(class_name.clone(), format!("__get_{field_name}")))?;
    let prefix = ctx.strings.module_prefix();
    if prefix.is_empty() || !body.starts_with(&format!("perry_method_{prefix}__")) {
        return None;
    }
    Some(DirectGetter {
        receiver: object,
        class_name,
        class_id: *class_id,
        name: field_name,
        kind: *kind,
        receiver_is_brand_owner: *receiver_is_brand_owner,
        body: body.clone(),
    })
}

/// The value `getter` gives for the evaluated receiver `obj`; `property` is
/// the storage key of the by-name read.
pub(super) fn emit(
    ctx: &mut FnCtx<'_>,
    getter: &DirectGetter<'_>,
    obj: &str,
    property: &str,
) -> Result<String> {
    if super::private_facts::brand_holds(ctx, getter.receiver, getter.class_id) {
        return Ok(ctx.block().call(DOUBLE, &getter.body, &[(DOUBLE, obj)]));
    }
    // The declaring class's completed static shape carries its brand.
    let static_id =
        crate::codegen::static_private_class::class_static_private_final(ctx, getter.class_name)
            .map(|(id, _)| id);
    let direct_idx = ctx.new_block("pgetter.direct");
    let miss_idx = ctx.new_cold_block("pgetter.miss");
    let join_idx = ctx.new_block("pgetter.join");
    let direct_l = ctx.block_label(direct_idx);
    let miss_l = ctx.block_label(miss_idx);
    let join_l = ctx.block_label(join_idx);
    let site = emit_private_site_cache(ctx, 1);
    emit_private_site_probe(
        ctx,
        obj,
        getter.class_id,
        &site,
        static_id,
        &direct_l,
        &miss_l,
    );

    ctx.current_block = direct_idx;
    let direct = ctx.block().call(DOUBLE, &getter.body, &[(DOUBLE, obj)]);
    let direct_end = ctx.block_label(ctx.current_block);
    ctx.block().br(&join_l);

    ctx.current_block = miss_idx;
    // Loading the lexical brand context cannot collect.
    let brand_owner = if getter.receiver_is_brand_owner {
        obj.to_string()
    } else {
        super::this_super_call::load_private_brand_owner(ctx)
    };
    let name = emit_string_literal_global(ctx, getter.name);
    let guarded = ctx.block().call(
        DOUBLE,
        "js_private_guard_site",
        &[
            (DOUBLE, obj),
            (DOUBLE, &brand_owner),
            (I32, &getter.class_id.to_string()),
            (PTR, &name),
            (I32, &getter.name.len().to_string()),
            (I32, &getter.kind.to_string()),
            (I32, "0"),
            (PTR, &site),
        ],
    );
    let slow = super::private_field_site::emit_private_member_get(ctx, &guarded, property);
    let slow_end = ctx.block_label(ctx.current_block);
    ctx.block().br(&join_l);

    ctx.current_block = join_idx;
    Ok(ctx
        .block()
        .phi(DOUBLE, &[(&direct, &direct_end), (&slow, &slow_end)]))
}

#[cfg(test)]
#[path = "private_getter_tests.rs"]
mod tests;
