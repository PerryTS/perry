//! Check mode of a for-of that reads a Map's or Set's entries without asking
//! (wpfacts `collection_walks`).

use super::{check, covered, site_arg, tick, Fact};
use crate::expr::FnCtx;
use crate::types::{DOUBLE, I32, I64};

/// `iterator` is what the loop's question (`js_collection_walk_iterator`)
/// answered for `source`: `undefined`, or the fact is wrong.
pub(crate) fn collection_walk(ctx: &mut FnCtx<'_>, source: &str, iterator: &str) {
    covered(Fact::CollectionWalk, || serde_json::json!({}));
    let miss = ctx.new_cold_block("collection_walk.verify_miss");
    let next = ctx.new_block("collection_walk.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    tick(ctx);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(iterator);
    let own = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_UNDEFINED_I64);
    blk.cond_br(&own, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = site_arg(
        ctx,
        "a Map or Set with its intrinsic iteration",
        Fact::CollectionWalk,
        &[],
    );
    let _ = check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, source)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}
