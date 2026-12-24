//! BIGINT64: an element of a BigInt64Array / BigUint64Array as its 64 bits
//! (`expr::bigint64`). The receiver selects the kind; its header proves it
//! at each access exactly as a declared Number kind's (`Proof::Brand`), and
//! the element is one `i64` load. Every other case takes the complete
//! `[[Get]]` (`js_dyn_index_get`), whose BigInt gives its lowest limb; any
//! other result (`undefined` past the end) clears the returned flag for the
//! consuming operator to throw on.

use anyhow::Result;
use perry_hir::Expr;

use super::{with_receiver_and_key, Admit, Proof, KIND_BIGINT64, KIND_BIGUINT64};
use crate::expr::FnCtx;
use crate::types::{DOUBLE, I1, I64};

/// `object[index]`: `(bits, is_bigint)`.
pub(crate) fn lower_bits(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    unsigned: bool,
) -> Result<(String, String)> {
    let kind = if unsigned {
        KIND_BIGUINT64
    } else {
        KIND_BIGINT64
    };
    let integer_index =
        crate::expr::index_get::numeric_index_has_integer_array_index_proof(ctx, index);
    with_receiver_and_key(ctx, object, index, |ctx, boxed, key| {
        let slow = ctx.new_cold_block("tabig.get.slow");
        let limb = ctx.new_block("tabig.get.limb");
        let done = ctx.new_block("tabig.get.done");
        let slow_l = ctx.block_label(slow);
        let limb_l = ctx.block_label(limb);
        let done_l = ctx.block_label(done);
        let admit = Admit {
            kind,
            integer_index,
            proven: Proof::Brand,
            hoisted: None,
            in_range: false,
            drop_bounds: false,
            in_bounds: false,
            held: None,
            fixed: None,
        };
        let ptr = super::emit_admitted_address(ctx, boxed, key, &admit, &slow_l);
        let fast = ctx.block().load(I64, &ptr);
        let fast_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = slow;
        let key = key.number(ctx);
        let value = ctx.block().call(
            DOUBLE,
            "js_dyn_index_get",
            &[(DOUBLE, boxed), (DOUBLE, &key)],
        );
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(&value);
        let top = blk.lshr(I64, &bits, "48");
        let big = blk.icmp_eq(I64, &top, crate::nanbox::BIGINT_TAG_TOP16_I64);
        let miss_end = blk.label.clone();
        blk.cond_br(&big, &limb_l, &done_l);
        ctx.current_block = limb;
        let low = crate::expr::bigint64::unbox_low_bits(ctx, &value);
        let limb_end = ctx.block().label.clone();
        ctx.block().br(&done_l);
        ctx.current_block = done;
        let blk = ctx.block();
        let bits = blk.phi(
            I64,
            &[(&fast, &fast_end), ("0", &miss_end), (&low, &limb_end)],
        );
        let ok = blk.phi(
            I1,
            &[
                ("true", &fast_end),
                ("false", &miss_end),
                ("true", &limb_end),
            ],
        );
        Ok((bits, ok))
    })
}
