//! Check mode of the absent read (RAYBOX15, `expr::wpfacts_access`
//! `prove_absent`): the facts say no receiver class has the key, on the
//! instance or on its prototype chain, so the read is the constant
//! `undefined` and nothing else of it is left in the code to check.

use super::{check, covered, enabled, site_arg, tick, Fact};
use crate::expr::FnCtx;
use crate::types::{DOUBLE, I32, I64};

/// The receiver `recv` is an object, and [[HasProperty]] (ECMA-262 10.1.7.1)
/// of `property` is false on it. The query runs no getter; a read whose claim
/// holds has no Proxy on the chain, so it runs no program code at all.
pub(crate) fn absent_key(ctx: &mut FnCtx<'_>, recv: &str, property: &str, classes: &[u32]) {
    if !enabled() {
        return;
    }
    covered(
        Fact::AbsentKey,
        || serde_json::json!({ "key": property, "classes": classes }),
    );
    let object = ctx.new_block("absent_key.object");
    let miss = ctx.new_cold_block("absent_key.verify_miss");
    let next = ctx.new_block("absent_key.admitted");
    let (object_l, miss_l, next_l) = (
        ctx.block_label(object),
        ctx.block_label(miss),
        ctx.block_label(next),
    );
    tick(ctx);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(recv);
    let test = crate::expr::receiver_range::emit_fused_receiver_test(blk, &bits);
    blk.cond_br(&test.is_object_pointer, &object_l, &miss_l);
    ctx.current_block = object;
    let key = ctx.strings.intern(property);
    let key_global = format!("@{}", ctx.strings.entry(key).handle_global);
    let blk = ctx.block();
    let key_box = blk.load(DOUBLE, &key_global);
    let has = blk.call(
        DOUBLE,
        "js_object_has_property",
        &[(DOUBLE, recv), (DOUBLE, &key_box)],
    );
    let has_bits = blk.bitcast_double_to_i64(&has);
    let lacks = blk.icmp_eq(I64, &has_bits, crate::nanbox::TAG_FALSE_I64);
    blk.cond_br(&lacks, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = site_arg(
        ctx,
        &format!("no {property} on the receiver or its chain"),
        Fact::AbsentKey,
        classes,
    );
    let _ = check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, recv)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}
