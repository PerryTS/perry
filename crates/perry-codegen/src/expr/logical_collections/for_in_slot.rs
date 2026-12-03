//! `o[k]` of a for-in loop's own receiver and key (DYNP2 R4): the read takes
//! the value from inline slot `i` when the loop fact says key `i` lives there.
//!
//! The loop `for (const k in o) ... o[k] ...` binds `k = __keys[__i]`; when
//! the begin returned the receiver's own key list `K0` in place under a fact
//! with `FACT_SLOTS` (bit 60: key position `i < n` is inline slot `i` while
//! the receiver's layout word is the fact's word `W0`, no accessor key), the
//! read is the record's own dispatch: `i < n` and the word is `W0`, so `k` is
//! `K0[i]` and slot `i` holds its data value; every other fact takes the
//! generic keyed read, unchanged.
//!
//! The slot word needs no test. The hole reaches a visited key's slot only
//! by a delete, and a delete takes the receiver off the fact's word
//! (`ordinary_keys_enum_tests::a_delete_moves_the_word_of_a_slots_fact`): a
//! receiver on `W0` again has every key of `W0` stored, slot by slot; an
//! absent optional key of a masked fact is never visited. An I32 lane word
//! is never a for-in subject's (wpfacts keeps rest lanes to classes no
//! dynamic-key reader reaches), and the bare null pointer is no slot value.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::types::{DOUBLE, I32, I64, I8};

/// `FACT_SLOTS` (bit 60 of the fact) as bit 28 of `fact >> 32`.
const SLOTS_HI: u64 = 1 << 28;

/// For-in head bindings a body read may name (DYNP2 R4).
#[derive(Default)]
pub(crate) struct ForInKeyBinds {
    /// Loop key local `k` (immutable, bound from `__keys[__i]`) -> the loop's
    /// receiver local and counter local.
    pub keys: std::collections::HashMap<u32, (u32, u32)>,
    /// Immutable local -> the immutable local it was bound from
    /// (`const __forin_obj = o`): the receiver local holds `o`'s value.
    pub sources: std::collections::HashMap<u32, u32>,
}

/// Is `src` a binding whose every read in this function yields the value it
/// had when another binding copied it: a plain local, never assigned after
/// its declaration, not a module global, not boxed, not a capture.
fn stable_local(ctx: &FnCtx<'_>, src: u32) -> bool {
    !ctx.reassigned_locals.contains(&src)
        && !ctx.module_globals.contains_key(&src)
        && !ctx.boxed_vars.contains(&src)
        && !ctx.closure_captures.contains_key(&src)
}

/// Record a `let`'s for-in role (from `let_stmt`): an immutable copy of a
/// stable local, or a loop key bound from the loop's keys at its counter.
pub(crate) fn note_let(ctx: &mut FnCtx<'_>, id: u32, init: Option<&Expr>, immutable: bool) {
    if !immutable {
        return;
    }
    match init {
        Some(Expr::LocalGet(src)) if stable_local(ctx, *src) => {
            ctx.for_in.binds.sources.insert(id, *src);
        }
        Some(Expr::IndexGet { object, index, .. }) => {
            if let (Expr::LocalGet(keys), Expr::LocalGet(idx)) = (object.as_ref(), index.as_ref())
                && let Some(recv) = ctx.for_in_keys_locals.get(keys).copied()
            {
                ctx.for_in.binds.keys.insert(id, (recv, *idx));
            }
        }
        _ => {}
    }
}

/// The receiver local and counter local of `o[k]` when it is a read of the
/// loop's own receiver at the loop's own key, inside the loop's function.
fn slot_read_site(ctx: &FnCtx<'_>, expr: &Expr) -> Option<(u32, u32)> {
    // `element_offset` is the read's site id (fact lookups), not a shape.
    let Expr::IndexGet { object, index, .. } = expr else {
        return None;
    };
    let (Expr::LocalGet(o), Expr::LocalGet(k)) = (object.as_ref(), index.as_ref()) else {
        return None;
    };
    let (recv, idx) = *ctx.for_in.binds.keys.get(k)?;
    let same = *o == recv || ctx.for_in.binds.sources.get(&recv) == Some(o);
    (same && ctx.for_in_facts.contains_key(&recv)).then_some((recv, idx))
}

/// The R4 read of `expr`, or `None` when it is not such a site.
pub(crate) fn lower_slot_read(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<Option<String>> {
    let Some((recv, idx_id)) = slot_read_site(ctx, expr) else {
        return Ok(None);
    };
    let Expr::IndexGet { object, index, .. } = expr else {
        unreachable!()
    };
    let Expr::LocalGet(k) = index.as_ref() else {
        unreachable!()
    };
    let fact_slot = ctx.for_in_facts[&recv].clone();
    let fact = ctx.block().load(I64, &fact_slot);
    let i = if let Some(i32_slot) = ctx.i32_counter_slots.get(&idx_id).cloned() {
        let n = ctx.block().load(I32, &i32_slot);
        ctx.block().sext(I32, &n, I64)
    } else {
        let d = crate::expr::lower_expr(ctx, &Expr::LocalGet(idx_id))?;
        ctx.block().fptosi(DOUBLE, &d, I64)
    };
    // `FACT_SLOTS` set and `i < n` in one compare: `(fact >> 32) & 0x1fffffff`
    // is `2^28 + n` with the bit and below `2^28` without it, so
    // `i + 2^28 < it` holds exactly then (the counter is below 2^31).
    let hi = ctx.block().lshr(I64, &fact, "32");
    let sn = ctx.block().and(I64, &hi, &(2 * SLOTS_HI - 1).to_string());
    let ib = ctx.block().add(I64, &i, &SLOTS_HI.to_string());
    let on_slots = ctx.block().icmp_ult(I64, &ib, &sn);
    let word_b = ctx.new_block("forin.slot.word");
    let hit_b = ctx.new_block("forin.slot.hit");
    let gen_b = ctx.new_block("forin.slot.generic");
    let join_b = ctx.new_block("forin.slot.join");
    let word_l = ctx.block_label(word_b);
    let hit_l = ctx.block_label(hit_b);
    let gen_l = ctx.block_label(gen_b);
    let join_l = ctx.block_label(join_b);
    ctx.block().cond_br(&on_slots, &word_l, &gen_l);
    // The receiver's layout word is still the fact's word `W0`.
    ctx.current_block = word_b;
    let obj_v = crate::expr::lower_expr(ctx, object)?;
    let obj_i = crate::expr::helpers::unbox_to_i64(ctx.block(), &obj_v);
    let obj_p = ctx.block().inttoptr(I64, &obj_i);
    let word_p = ctx.block().gep(I8, &obj_p, &[(I64, "4")]);
    let word = ctx.block().load(I32, &word_p);
    let w0 = ctx.block().trunc(I64, &fact, I32);
    let same = ctx.block().icmp_eq(I32, &word, &w0);
    ctx.block().cond_br(&same, &hit_l, &gen_l);
    // Slot `i` holds key `i`'s value.
    ctx.current_block = hit_b;
    let base =
        crate::target_layout::object_slot_base_bytes(ctx.target_triple, ctx.program_layouts.form())
            .to_string();
    let slots_p = ctx.block().gep(I8, &obj_p, &[(I64, &base)]);
    let slot_p = ctx.block().gep(I64, &slots_p, &[(I64, &i)]);
    let hit_v = ctx.block().load(DOUBLE, &slot_p);
    let hit_end = ctx.block().label.clone();
    ctx.block().br(&join_l);
    // Every miss: the generic keyed read, lowered with this site's key
    // binding set aside so it does not take this arm again.
    ctx.current_block = gen_b;
    let bind = ctx.for_in.binds.keys.remove(k);
    let gen_v = crate::expr::index_get::lower(ctx, expr);
    if let Some(b) = bind {
        ctx.for_in.binds.keys.insert(*k, b);
    }
    let gen_v = gen_v?;
    let gen_end = ctx.block().label.clone();
    ctx.block().br(&join_l);
    ctx.current_block = join_b;
    Ok(Some(ctx.block().phi(
        DOUBLE,
        &[
            (hit_v.as_str(), hit_end.as_str()),
            (gen_v.as_str(), gen_end.as_str()),
        ],
    )))
}
