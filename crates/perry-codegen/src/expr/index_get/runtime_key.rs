//! Array element reads through a dynamic key: the exact runtime-key helper,
//! the canonical signed-i32 split in front of it, and the boxed-receiver
//! string-key read.
//!
//! Split out of `index_get.rs` to stay under the 2,000-line cap (#10750).
//! Pure mechanical move — the items below are verbatim copies (only their
//! visibility is widened to `pub(super)` so the trunk's call sites keep
//! compiling).
//!
//! # Rooting (Layer 1, slice 4)
//!
//! Listed in `crate::rooting`'s `MIGRATED_MODULES`, and the listing is
//! vacuous on the committed source: these helpers take operands their caller
//! has already lowered (and rooted), and lower no user expression of their
//! own, so there is no window for a root to span.

use crate::expr::index_get::guarded_array::BoundedReadMode;
use anyhow::Result;

use crate::types::{DOUBLE, I32};

use super::FnCtx;

pub(super) fn lower_array_index_get_via_runtime_key(
    ctx: &mut FnCtx<'_>,
    arr_box: &str,
    idx_double: &str,
    coerce_numeric_fallback: bool,
) -> String {
    super::guarded_array::emit_read_cold(
        ctx,
        arr_box,
        "0",
        idx_double,
        "0",
        coerce_numeric_fallback,
        None,
    )
}

/// How the read may leave the fast lane, and what is known of it.
pub(crate) struct CanonicalReadMode<'a> {
    pub(crate) require_numeric_layout: bool,
    pub(crate) coerce_numeric_fallback: bool,
    pub(crate) preserve_claimed_receiver_fallback: bool,
    pub(crate) receiver_slot: Option<&'a str>,
    pub(crate) proven: Option<super::proven_array::Proven>,
    pub(crate) key: Option<crate::expr::index_key::KeyFact>,
}

/// Split a dynamic numeric array key into the signed-i32 element tier and the
/// full JavaScript property-key tier without speculatively truncating it.
///
/// A numeric type annotation does not prove array-index semantics: fractional,
/// negative, non-finite and large integral values are all named properties (or
/// out-of-range indices), not signed-i32 elements. At the same time, branded
/// numeric aliases and number-returning calls frequently lose the static range
/// fact that would let [`numeric_index_has_integer_array_index_proof`] select
/// the guarded element load. Recognize the profitable subset at runtime and
/// leave every rejected value on the existing exact helper.
///
/// Admission reuses native integer provenance or the shared normalizer. Its
/// ordered range branch dominates `fptosi`; rejected keys retain their
/// original boxed value for exact property-key handling.
pub(super) fn lower_array_index_get_via_canonical_i32_split(
    ctx: &mut FnCtx<'_>,
    arr_box: &str,
    idx_double: &str,
    index: &perry_hir::Expr,
    CanonicalReadMode {
        require_numeric_layout,
        coerce_numeric_fallback,
        preserve_claimed_receiver_fallback,
        receiver_slot,
        proven,
        key,
    }: CanonicalReadMode<'_>,
) -> Result<String> {
    // Key signs: a key the facts prove a non-negative int32 is an array
    // index at every evaluation. It takes the element tier with no
    // normalizer and no sign test, the tier's own cold read serves every
    // miss, and the property-key arm does not exist. A wide array index
    // (below 2^32 - 1, `index_key::KeyFact`) is read unsigned: it takes this
    // form where every element arm of the tier is behind `idx <u n`.
    if let Some(fact) =
        key.filter(|k| k.nonneg && (!k.wide || super::guarded_array::unsigned_bound_covers(proven)))
    {
        let idx_i32 = crate::expr::index_key::exact_i32(ctx, idx_double, fact);
        return match proven {
            Some(proven) => Ok(super::proven_array::lower_bounded(
                ctx,
                arr_box,
                &idx_i32,
                proven,
                coerce_numeric_fallback,
                None,
            )),
            None => super::guarded_array::lower_guarded_array_index_get_bounded(
                ctx,
                arr_box,
                &idx_i32,
                "aidx.dynamic",
                BoundedReadMode {
                    require_numeric_layout,
                    coerce_numeric_fallback,
                    receiver_slot,
                    negative_exit: None,
                },
            ),
        };
    }
    let element_idx = ctx.new_block("aidx.canonical");
    let runtime_idx = ctx.new_block("aidx.runtime_key");
    let merge_idx = ctx.new_block("aidx.dynamic_merge");
    let element_label = ctx.block_label(element_idx);
    let runtime_label = ctx.block_label(runtime_idx);
    let merge_label = ctx.block_label(merge_idx);

    // N10: when every element arm of the tier is behind `idx <u n`, the
    // sign test moves off the hit: the bound declines a negative key (it is
    // at least 2^31 unsigned), and the tier's miss arm sends a negative key
    // to the runtime arm below before its own cold read. A non-negative miss
    // keeps the tier's cold read, so every key takes the arm it takes today.
    let fold = super::guarded_array::unsigned_bound_covers(proven);
    // Key signs: an int32 key that may be negative is its `i32` with no
    // normalizer; its sign is tested as any other key's.
    let idx_i32 = match key {
        Some(fact) => crate::expr::index_key::exact_i32(ctx, idx_double, fact),
        None if fold => crate::expr::index_key::normalize_unsigned(ctx, idx_double, Some(index)),
        None => crate::expr::index_key::normalize(ctx, idx_double, Some(index)),
    };
    let negative_exit = fold.then(|| runtime_label.clone());
    if fold {
        ctx.block().br(&element_label);
    } else {
        let is_canonical_i32 = ctx.block().icmp_sge(I32, &idx_i32, "0");
        ctx.block()
            .cond_br(&is_canonical_i32, &element_label, &runtime_label);
    }

    ctx.current_block = element_idx;
    // A canonical key under a wpfacts proof takes the proven tier
    // (`proven_array`); every other key keeps its exact runtime arm.
    let element_value = match proven {
        Some(fact) => super::proven_array::lower_bounded(
            ctx,
            arr_box,
            &idx_i32,
            fact,
            coerce_numeric_fallback,
            negative_exit.as_deref(),
        ),
        None => super::guarded_array::lower_guarded_array_index_get_bounded(
            ctx,
            arr_box,
            &idx_i32,
            "aidx.dynamic",
            BoundedReadMode {
                require_numeric_layout,
                coerce_numeric_fallback,
                receiver_slot,
                negative_exit: negative_exit.as_deref(),
            },
        )?,
    };
    let element_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = runtime_idx;
    let runtime_value = if preserve_claimed_receiver_fallback {
        // An erased Array declaration is a claim rather than a receiver-tag
        // proof. Keep the established SSO-string receiver arm for the exact
        // property-key fallback; only the guarded canonical tier may consume
        // the receiver as an array without first classifying it.
        lower_claimable_array_string_key_get(ctx, arr_box, idx_double)
    } else {
        lower_array_index_get_via_runtime_key(ctx, arr_box, idx_double, coerce_numeric_fallback)
    };
    let runtime_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    Ok(ctx.block().phi(
        DOUBLE,
        &[
            (&element_value, &element_end),
            (&runtime_value, &runtime_end),
        ],
    ))
}

/// Read a string-valued key from a receiver admitted by an erased Array type.
///
/// The ordinary array ABI takes an already-unboxed `ArrayHeader*`, which loses
/// an SSO String's tag/payload before the runtime can validate the claim. Keep
/// the receiver boxed until that immediate representation is separated; heap
/// Strings remain real pointers and are classified inside the array-key helper,
/// while every other value retains the established fallback.
pub(super) fn lower_claimable_array_string_key_get(
    ctx: &mut FnCtx<'_>,
    arr_box: &str,
    idx_double: &str,
) -> String {
    super::guarded_array::emit_read_cold(ctx, arr_box, "0", idx_double, "0", false, None)
}
