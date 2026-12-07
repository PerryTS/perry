//! The for-in deletion check `keys[i] in obj` (DYNP E3c/E3d, DYNP2 R3) as a
//! native `i1`: the value arm of `Expr::In` boxes it, a test (`if`) branches on
//! it directly, so the layout word hit reaches the body without a Boolean
//! value in between (moved out of `logical_collections.rs`).

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::{lower_expr, FnCtx};
use crate::types::{DOUBLE, I64};

/// The for-in loops' scratch slots (I64 allocas), keyed by receiver local.
#[derive(Default)]
pub(crate) struct ForInSlots {
    /// DYNP E13: the bound slot, written by `js_for_in_begin`.
    pub lens: std::collections::HashMap<u32, String>,
    /// DYNP2 R3: the mask slot, written by `js_for_in_begin` beside a masked
    /// fact: bit `i` set when key `i` of the in-place keys is visited.
    pub masks: std::collections::HashMap<u32, String>,
    /// DYNP2 R3: the key offset slot, written once after the begin: the
    /// element offset in words of the loop's key list (the mask's top byte;
    /// nonzero only for in-place keys of an attributed list).
    pub offs: std::collections::HashMap<u32, String>,
    /// DYNP2 R3: for-in keys local -> its receiver's key offset slot (linked by
    /// the loop's deletion check), read by the body's key read.
    pub key_offs: std::collections::HashMap<u32, String>,
    /// DYNP2 R4: the loop key bindings a body read `o[k]` names.
    pub binds: super::for_in_slot::ForInKeyBinds,
}

/// `keys[i] in o` of a loop whose fact this function took (`Expr::ForInKeys`):
/// `keys` the loop's snapshot local, `i` its counter local.
pub(crate) fn is_for_in_live(ctx: &FnCtx<'_>, property: &Expr, object: &Expr) -> bool {
    matches!(
        (property, object),
        (Expr::IndexGet { element_offset: 0, index, object: keys, .. }, Expr::LocalGet(o))
            if matches!(index.as_ref(), Expr::LocalGet(_))
                && matches!(keys.as_ref(), Expr::LocalGet(_))
                && ctx.for_in_facts.contains_key(o)
    )
}

/// The check's answer as `i1`; only for [`is_for_in_live`] operands.
pub(crate) fn lower_for_in_live_test(
    ctx: &mut FnCtx<'_>,
    property: &Expr,
    object: &Expr,
) -> Result<String> {
    let (
        Expr::IndexGet {
            index,
            object: keys,
            ..
        }
        | Expr::RegionOut {
            index,
            object: keys,
            ..
        },
        Expr::LocalGet(o),
    ) = (property, object)
    else {
        unreachable!()
    };
    let slot = ctx.for_in_facts[o].clone();
    if let Expr::LocalGet(k) = keys.as_ref() {
        ctx.for_in_snapshots.insert(*k);
    }
    // Three local reads and a load: nothing allocates before the call.
    let obj_v = lower_expr(ctx, object)?;
    let keys_v = lower_expr(ctx, keys)?;
    let idx = lower_expr(ctx, index)?;
    let fact = ctx.block().load(I64, &slot);
    // A layout fact answers in compiled code (DYNP E3d): for `i < n`
    // (fact bits 32..62, no table bit) the key is the layout's key `i`,
    // live while the receiver's layout word is still the fact's word
    // `W0` (see `key_live_by_fact`). Everything else calls.
    let i = ctx.block().fptosi(DOUBLE, &idx, I64);
    // DYNP2 R3: the body's key read (`lower_for_in_key`) adds the
    // loop's key offset (set once after the begin) to the counter.
    if let (Expr::LocalGet(k), Some(off_slot)) = (keys.as_ref(), ctx.for_in.offs.get(o).cloned()) {
        ctx.for_in.key_offs.insert(*k, off_slot);
    }
    let hi = ctx.block().lshr(I64, &fact, "32");
    // Bits 32..59 hold n (below 2^28); bit 62 (a table fact) lands in bit
    // 30 of `hi`, bit 61 (a masked fact) in bit 29: either keeps the fact
    // off the layout prefix test. Bit 60 (DYNP2 R4 FACT_SLOTS, bit 28 of
    // `hi`) is masked off the bound.
    // The layout bound: `n` of a layout fact, 0 off the prefix (one
    // loop-invariant value, so each key compares the counter once).
    let n_tbl = ctx.block().and(I64, &hi, "1879048191");
    let on_prefix = ctx.block().icmp_ult(I64, &n_tbl, "536870912");
    let lay_n = ctx
        .block()
        .select(crate::types::I1, &on_prefix, I64, &n_tbl, "0");
    let layout_hit = ctx.block().icmp_ult(I64, &i, &lay_n);
    let word_b = ctx.new_block("forin.live.word");
    let masked_b = ctx.new_block("forin.live.masked");
    let mbit_b = ctx.new_block("forin.live.mbit");
    let tbl_b = ctx.new_block("forin.live.table");
    let call_b = ctx.new_block("forin.live.call");
    let join_b = ctx.new_block("forin.live.join");
    let word_l = ctx.block_label(word_b);
    let masked_l = ctx.block_label(masked_b);
    let mbit_l = ctx.block_label(mbit_b);
    let tbl_l = ctx.block_label(tbl_b);
    let call_l = ctx.block_label(call_b);
    let join_l = ctx.block_label(join_b);
    ctx.block().cond_br(&layout_hit, &word_l, &masked_l);
    ctx.current_block = word_b;
    let obj_i = crate::expr::helpers::unbox_to_i64(ctx.block(), &obj_v);
    let obj_p = ctx.block().inttoptr(I64, &obj_i);
    let word_p = ctx.block().gep(crate::types::I8, &obj_p, &[(I64, "4")]);
    let word = ctx.block().load(crate::types::I32, &word_p);
    let w0 = ctx.block().trunc(I64, &fact, crate::types::I32);
    let same = ctx.block().icmp_eq(crate::types::I32, &word, &w0);
    let word_end = ctx.block().label.clone();
    ctx.block().cond_br(&same, &join_l, &call_l);
    // DYNP2 R3, a masked fact (bit 61, which kept it off the layout
    // test above): key `i < n` is layout key `i` while the word is
    // `W0` (the layout fact's word test, shared), visited only when
    // bit `i` of the loop's mask is set. A clear bit is a key the
    // begin did not see as own enumerable (an absent optional key or
    // a non-enumerable one): not visited, as the snapshot would not
    // hold it. Every other fact asks the table arm.
    ctx.current_block = masked_b;
    let mflag = ctx.block().and(I64, &fact, &(1u64 << 61).to_string());
    let is_masked = ctx.block().icmp_ne(I64, &mflag, "0");
    ctx.block().cond_br(&is_masked, &mbit_l, &tbl_l);
    // The counter is below the loop's bound, which for a masked fact is its
    // `n <= 56` (the begin's in-place keys): bit `i` of the mask is key `i`'s.
    ctx.current_block = mbit_b;
    let mask_slot = ctx.for_in.masks.get(o).cloned();
    let visit = match mask_slot {
        Some(ms) => {
            let mask = ctx.block().load(I64, &ms);
            let sh = ctx.block().and(I64, &i, "63");
            let m = ctx.block().lshr(I64, &mask, &sh);
            ctx.block().trunc(I64, &m, crate::types::I1)
        }
        None => "false".to_string(),
    };
    let skip_end = ctx.block().label.clone();
    ctx.block().cond_br(&visit, &word_l, &join_l);
    // ENUMDYN, a table fact covering the counter: the snapshot's key `i` is
    // still the receiver's current table entry `base + i`, with no hole in
    // the table (`key_live_by_fact`'s table arm, in compiled code). Every
    // other answer calls.
    ctx.current_block = tbl_b;
    let covers = super::for_in_slot::emit_table_fact_covers(ctx, &hi, &i);
    let tkey_b = ctx.new_block("forin.live.tkey");
    let tkey_l = ctx.block_label(tkey_b);
    ctx.block().cond_br(&covers, &tkey_l, &call_l);
    ctx.current_block = tkey_b;
    // The snapshot's key `i` (plus the loop's key offset, as the body's key
    // read takes it).
    let ki = match ctx.for_in.offs.get(o).cloned() {
        Some(off_slot) => {
            let off = ctx.block().load(I64, &off_slot);
            ctx.block().add(I64, &i, &off)
        }
        None => i.clone(),
    };
    let arr = crate::expr::helpers::unbox_to_i64(ctx.block(), &keys_v);
    let arr_p = ctx.block().inttoptr(I64, &arr);
    let elems = ctx.block().gep(
        crate::types::I8,
        &arr_p,
        &[(
            I64,
            &crate::target_layout::ARRAY_HEADER_SIZE_BYTES.to_string(),
        )],
    );
    let key_p = ctx.block().gep(I64, &elems, &[(I64, &ki)]);
    let key = ctx.block().load(I64, &key_p);
    super::for_in_slot::emit_table_entry(ctx, &obj_v, &fact, &i, &key, &call_l);
    let tbl_end = ctx.block().label.clone();
    ctx.block().br(&join_l);
    ctx.current_block = call_b;
    let called = ctx.block().call(
        DOUBLE,
        "js_for_in_key_live",
        &[
            (DOUBLE, &obj_v),
            (DOUBLE, &keys_v),
            (DOUBLE, &idx),
            (I64, &fact),
        ],
    );
    let called_bits = ctx.block().bitcast_double_to_i64(&called);
    let called_bit = ctx
        .block()
        .icmp_eq(I64, &called_bits, crate::nanbox::TAG_TRUE_I64);
    let call_end = ctx.block().label.clone();
    ctx.block().br(&join_l);
    ctx.current_block = join_b;
    Ok(ctx.block().phi(
        crate::types::I1,
        &[
            ("true", word_end.as_str()),
            ("false", skip_end.as_str()),
            ("true", tbl_end.as_str()),
            (called_bit.as_str(), call_end.as_str()),
        ],
    ))
}
