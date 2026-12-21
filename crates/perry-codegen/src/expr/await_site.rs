//! Witness the normal continuation after either step driver path.
use super::{compare::typeof_literal_tag, receiver_range, FnCtx};
use crate::nanbox::{self, double_literal};
use crate::types::{DOUBLE, I1, I32, I64};
use crate::verify_facts::{self, Fact};

pub(super) fn witness(ctx: &mut FnCtx<'_>, id: u32, value: &str) {
    let Some(claim) = ctx.wpfacts.resume_inputs.get(&id).cloned() else {
        return;
    };
    verify_facts::tick(ctx);
    let b = ctx.block();
    let bits = b.bitcast_double_to_i64(value);
    let tag = b.call(I32, "js_value_typeof_tag", &[(DOUBLE, value)]);
    let mut ok = "false".to_owned();
    // Primitive bits match perry_wpfacts::model::prim. The typeof tag
    // conflates null and objects and does not distinguish the Booleans.
    for (mask, word) in [
        (4, nanbox::TAG_TRUE_I64),
        (256, nanbox::TAG_FALSE_I64),
        (8, nanbox::TAG_NULL_I64),
        (16, nanbox::TAG_UNDEFINED_I64),
    ] {
        if claim.primitives & mask != 0 {
            let yes = b.icmp_eq(I64, &bits, word);
            ok = b.or(I1, &ok, &yes);
        }
    }
    for (mask, kind) in [(1, "number"), (2, "string"), (32, "bigint"), (64, "symbol")] {
        if claim.primitives & mask != 0 {
            let mut yes = b.icmp_eq(I32, &tag, &typeof_literal_tag(kind).unwrap().to_string());
            if let ("number", Some((lo, hi))) = (kind, claim.interval) {
                let whole = b.call(DOUBLE, "llvm.floor.f64", &[(DOUBLE, value)]);
                let int = b.fcmp("oeq", &whole, value);
                let low = b.fcmp("oge", value, &double_literal(lo as f64));
                let high = b.fcmp("ole", value, &double_literal(hi as f64));
                yes = b.and(I1, &yes, &int);
                yes = b.and(I1, &yes, &low);
                yes = b.and(I1, &yes, &high);
                if !claim.zero_tol {
                    let nz = b.icmp_ne(I64, &bits, &i64::MIN.to_string());
                    yes = b.and(I1, &yes, &nz);
                }
            }
            ok = b.or(I1, &ok, &yes);
        }
    }
    if claim.other {
        let obj = b.icmp_eq(
            I32,
            &tag,
            &typeof_literal_tag("object").unwrap().to_string(),
        );
        let fun = b.icmp_eq(
            I32,
            &tag,
            &typeof_literal_tag("function").unwrap().to_string(),
        );
        let non_null = b.icmp_ne(I64, &bits, nanbox::TAG_NULL_I64);
        let object = b.and(I1, &obj, &non_null);
        let any = b.or(I1, &object, &fun);
        ok = b.or(I1, &ok, &any);
    } else if !claim.classes.is_empty() {
        let test = receiver_range::emit_fused_receiver_test(b, &bits);
        let raw = receiver_range::emit_handle(b, &test.biased);
        let ptr = b.select(I1, &test.is_object_pointer, I64, &raw, "0");
        let class = b.call(I32, "js_object_get_class_id", &[(I64, &ptr)]);
        for cid in &claim.classes {
            let yes = b.icmp_eq(I32, &class, &cid.to_string());
            ok = b.or(I1, &ok, &yes);
        }
    }
    let miss = ctx.new_cold_block("awaitsite.miss");
    let next = ctx.new_block("awaitsite.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    ctx.block().cond_br(&ok, &next_l, &miss_l);
    ctx.current_block = miss;
    let what = format!("awaitsite {id} {claim:?}");
    let site = verify_facts::site_arg(ctx, &what, Fact::AwaitSite, &claim.classes);
    verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, value)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}
