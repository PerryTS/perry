//! Rule R-TYPEOF-SET: `typeof x === "number"` / `"object"` / `"function"`
//! (or `!==`) of a local whose every object is a plain program object
//! (wpfacts `typeof_kinds`, `ElisionFacts::typeof_locals`).
//!
//! Such a local's word is a Number, one of its primitive kinds' tags, or a
//! `POINTER_TAG` pointer to a heap object without [[Call]]: no V8 or native
//! handle, no raw typed-array word, no function, no Proxy. So the generic
//! lowering's band table, heap kind byte, [[Call]] bit and classifier call
//! are unreachable, and the answer is a tag test (ECMA-262 13.5.3):
//!
//! - "number": not a pointer, not `undefined`/`null`/a boolean (one range
//!   compare), not the hole, and, only when the local may hold them, not a
//!   string tag and not the BigInt tag;
//! - "object": a pointer or `null`, when the local holds no Symbol and no
//!   String (a Symbol, and a legacy string-kind symbol, are pointers too);
//! - "function": `false`.
//!
//! Check mode (`PERRY_VERIFY_FACTS=1`): the classifier answers too, and a
//! different answer is a false fact (`perry_wpfacts_check_miss`, exit 86).
//! `PERRY_FACTS_TYPEOF_KINDS=0` exports no local, so this never applies.

use perry_hir::Expr;

use crate::types::{DOUBLE, I1, I32, I64};

use super::FnCtx;

/// wpfacts `model::prim` bits.
const K_STR: u16 = 1 << 1;
const K_BIGINT: u16 = 1 << 5;
const K_SYMBOL: u16 = 1 << 6;

/// The primitive kinds of `operand` when it is a read of a local the facts
/// prove holds plain objects only (module docs).
fn proven(ctx: &FnCtx<'_>, operand: &Expr) -> Option<(u32, u16)> {
    if ctx.wpfacts_off || crate::expr::typed_feedback_emission_enabled() {
        return None;
    }
    let Expr::LocalGet(id) = operand else {
        return None;
    };
    ctx.wpfacts.typeof_locals.get(id).map(|&k| (*id, k))
}

/// The `i1` of `typeof operand === <expected_tag>` (negated for `!==`)
/// from the tag of `value`, the lowered operand; `None` when the facts do
/// not prove it (module docs).
pub(super) fn try_lower(
    ctx: &mut FnCtx<'_>,
    operand: &Expr,
    value: &str,
    expected_tag: u32,
    negate: bool,
) -> Option<String> {
    let (id, kinds) = proven(ctx, operand)?;
    match expected_tag {
        1 if kinds & (K_SYMBOL | K_STR) == 0 => {}
        3 | 5 => {}
        _ => return None,
    }
    crate::facts_consumed::used();
    let what = format!("local {id} holds plain objects");
    crate::verify_facts::covered(
        crate::verify_facts::Fact::TypeofSet,
        || serde_json::json!({ "typeof": what, "tag": expected_tag }),
    );
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(value);
    let hit = match expected_tag {
        5 => "false".to_string(),
        1 => {
            let top = blk.lshr(I64, &bits, "48");
            let pointer = blk.icmp_eq(I64, &top, crate::nanbox::POINTER_TAG_TOP16_I64);
            let null = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_NULL_I64);
            blk.or(I1, &pointer, &null)
        }
        _ => {
            use crate::nanbox::*;
            let top = blk.lshr(I64, &bits, "48");
            let mut not_number = blk.icmp_eq(I64, &top, POINTER_TAG_TOP16_I64);
            let from_undefined = blk.sub(I64, &bits, TAG_UNDEFINED_I64);
            let immediate = blk.icmp_ult(
                I64,
                &from_undefined,
                &(TAG_TRUE - TAG_UNDEFINED + 1).to_string(),
            );
            not_number = blk.or(I1, &not_number, &immediate);
            let hole = blk.icmp_eq(I64, &bits, TAG_HOLE_I64);
            not_number = blk.or(I1, &not_number, &hole);
            if kinds & K_STR != 0 {
                // Emitted inline for speed; `value/string_word.rs` is the runtime's copy.
                let long = blk.icmp_eq(I64, &top, STRING_TAG_TOP16_I64);
                let short = blk.icmp_eq(I64, &top, SHORT_STRING_TAG_TOP16_I64);
                not_number = blk.or(I1, &not_number, &long);
                not_number = blk.or(I1, &not_number, &short);
            }
            if kinds & K_BIGINT != 0 {
                let big = blk.icmp_eq(I64, &top, BIGINT_TAG_TOP16_I64);
                not_number = blk.or(I1, &not_number, &big);
            }
            blk.xor(I1, &not_number, "true")
        }
    };
    witness(ctx, value, &hit, expected_tag, &what);
    Some(if negate {
        ctx.block().xor(I1, &hit, "true")
    } else {
        hit
    })
}

/// Check mode: the classifier gives the same answer as the tag test.
fn witness(ctx: &mut FnCtx<'_>, value: &str, hit: &str, expected_tag: u32, what: &str) {
    if !crate::verify_facts::enabled() {
        return;
    }
    let miss = ctx.new_block("typeofset.verify_miss");
    let next = ctx.new_block("typeofset.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    crate::verify_facts::tick(ctx);
    let tag = ctx
        .block()
        .call(I32, "js_value_typeof_tag", &[(DOUBLE, value)]);
    let blk = ctx.block();
    let generic = blk.icmp_eq(I32, &tag, &expected_tag.to_string());
    let same = blk.icmp_eq(I1, &generic, hit);
    blk.cond_br(&same, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(ctx, what, crate::verify_facts::Fact::TypeofSet, &[]);
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, value)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}
