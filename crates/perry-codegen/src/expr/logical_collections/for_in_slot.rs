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
//!
//! A table fact (ENUMDYN: the receiver's own keys are its overflow table, as
//! for an object whose keys were all added by computed name) is answered on
//! the generic arm's way in, from the receiver's current table: entry
//! `base + i` still holds `k` ([`emit_table_entry`]), the receiver plays no
//! exotic role (no meta state flag) and the entry holds its own data value
//! (no fixed-slot reference, no accessor): its value word is `o[k]`.

use anyhow::Result;
use perry_hir::Expr;

use crate::expr::FnCtx;
use crate::types::{DOUBLE, I32, I64, I8};

/// `FACT_SLOTS` (bit 60 of the fact) as bit 28 of `fact >> 32`.
const SLOTS_HI: u64 = 1 << 28;
/// A table fact's bit (`FACT_SLOW`, bit 62) as bit 30 of `fact >> 32`.
const TABLE_HI: u64 = 1 << 30;
/// The fact's `n` field (bits 32..59) in `fact >> 32`.
const N_MASK_HI: u64 = SLOTS_HI - 1;

/// `i < n` of a table fact, as one compare on `hi = fact >> 32`:
/// `hi & (TABLE_HI | N_MASK_HI)` is `2^30 + n` with the table bit and below
/// `2^28` without it, so `i + 2^30 < it` holds exactly then (the counter is
/// below 2^31). Answers the `i1`.
pub(crate) fn emit_table_fact_covers(ctx: &mut FnCtx<'_>, hi: &str, i: &str) -> String {
    let tn = ctx
        .block()
        .and(I64, hi, &(TABLE_HI | N_MASK_HI).to_string());
    let it = ctx.block().add(I64, i, &TABLE_HI.to_string());
    ctx.block().icmp_ult(I64, &it, &tn)
}

/// Continue in a fresh block when `cond` holds, else branch to `miss_l`.
fn then_or(ctx: &mut FnCtx<'_>, cond: &str, miss_l: &str, name: &str) {
    let next = ctx.new_block(name);
    let next_l = ctx.block_label(next);
    ctx.block().cond_br(cond, &next_l, miss_l);
    ctx.current_block = next;
}

/// A table fact's entry (ENUMDYN), under `i < n` of the fact: the receiver
/// `obj_v`'s CURRENT overflow table (its meta word's table, re-read here:
/// growth and compaction replace it) holds the key `key_bits` at entry
/// `base + i` (`base` the fact's low word) and has no hole, the answers of
/// `ordinary_keys::key_live_by_fact`'s table arm. Every other answer branches
/// to `miss_l`. Leaves the hit block current; answers the table's columns
/// address (`ptr`), its capacity and the entry (`i64`s).
pub(crate) fn emit_table_entry(
    ctx: &mut FnCtx<'_>,
    obj_v: &str,
    fact: &str,
    i: &str,
    key_bits: &str,
    miss_l: &str,
) -> (String, String, String) {
    use crate::runtime_abi as abi;
    // `ObjectHeader.meta` is the header's last word.
    let meta_off =
        crate::target_layout::object_slot_base_bytes(ctx.target_triple, ctx.program_layouts.form())
            - 8;
    let obj_i = crate::expr::helpers::unbox_to_i64(ctx.block(), obj_v);
    let obj_p = ctx.block().inttoptr(I64, &obj_i);
    let meta_p = ctx.block().gep(I8, &obj_p, &[(I64, &meta_off.to_string())]);
    let meta = ctx.block().load(I64, &meta_p);
    let has_meta = ctx.block().icmp_ne(I64, &meta, "0");
    then_or(ctx, &has_meta, miss_l, "forin.tbl.meta");
    let meta_b = ctx.block().inttoptr(I64, &meta);
    let t_p = ctx.block().gep(
        I8,
        &meta_b,
        &[(I64, &abi::OBJECT_META_OVERFLOW_OFFSET.to_string())],
    );
    let t = ctx.block().load(I64, &t_p);
    let has_t = ctx.block().icmp_ne(I64, &t, "0");
    then_or(ctx, &has_t, miss_l, "forin.tbl.len");
    let t_b = ctx.block().inttoptr(I64, &t);
    let len_p = ctx.block().gep(
        I8,
        &t_b,
        &[(I64, &abi::OVERFLOW_TABLE_LENGTH_OFFSET.to_string())],
    );
    let len = ctx.block().load(I32, &len_p);
    let len = ctx.block().zext(I32, &len, I64);
    let base = ctx.block().and(I64, fact, "4294967295");
    let pos = ctx.block().add(I64, &base, i);
    let in_len = ctx.block().icmp_ult(I64, &pos, &len);
    then_or(ctx, &in_len, miss_l, "forin.tbl.sum");
    let sum_p = ctx.block().gep(
        I8,
        &t_b,
        &[(I64, &abi::OVERFLOW_TABLE_SUMMARY_OFFSET.to_string())],
    );
    let sum = ctx.block().load(I32, &sum_p);
    let holes = ctx
        .block()
        .and(I32, &sum, &abi::OVERFLOW_SUMMARY_HOLES.to_string());
    let no_holes = ctx.block().icmp_eq(I32, &holes, "0");
    then_or(ctx, &no_holes, miss_l, "forin.tbl.key");
    let cap_p = ctx.block().gep(
        I8,
        &t_b,
        &[(I64, &abi::OVERFLOW_TABLE_CAPACITY_OFFSET.to_string())],
    );
    let cap = ctx.block().load(I32, &cap_p);
    let cap = ctx.block().zext(I32, &cap, I64);
    let cols = ctx.block().gep(
        I8,
        &t_b,
        &[(I64, &abi::OVERFLOW_TABLE_COLUMNS_OFFSET.to_string())],
    );
    // The keys column starts `3 * capacity` words into the columns.
    let cap3 = ctx.block().mul(I64, &cap, "3");
    let kpos = ctx.block().add(I64, &cap3, &pos);
    let key_p = ctx.block().gep(I64, &cols, &[(I64, &kpos)]);
    let key = ctx.block().load(I64, &key_p);
    let same = ctx.block().icmp_eq(I64, &key, key_bits);
    then_or(ctx, &same, miss_l, "forin.tbl.hit");
    (cols, cap, pos)
}

/// The table arm of the `o[k]` read (ENUMDYN): under a table fact covering
/// the counter, entry `base + i` of the receiver's current table holds `k`
/// and its own data value, on a receiver with no meta state flag; that
/// value, else a branch to `miss_l`. Leaves the hit block current.
fn emit_table_read(
    ctx: &mut FnCtx<'_>,
    obj_v: &str,
    fact: &str,
    i: &str,
    key_v: &str,
    miss_l: &str,
) -> String {
    use crate::runtime_abi as abi;
    let hi = ctx.block().lshr(I64, fact, "32");
    let covers = emit_table_fact_covers(ctx, &hi, i);
    then_or(ctx, &covers, miss_l, "forin.slot.tbl");
    let key_bits = ctx.block().bitcast_double_to_i64(key_v);
    let (cols, cap, pos) = emit_table_entry(ctx, obj_v, fact, i, &key_bits, miss_l);
    // A receiver in an exotic role (prototype, exotic read receiver, native
    // alias, sealed intrinsic) takes the generic read.
    let meta_off =
        crate::target_layout::object_slot_base_bytes(ctx.target_triple, ctx.program_layouts.form())
            - 8;
    let obj_i = crate::expr::helpers::unbox_to_i64(ctx.block(), obj_v);
    let obj_p = ctx.block().inttoptr(I64, &obj_i);
    let meta_p = ctx.block().gep(I8, &obj_p, &[(I64, &meta_off.to_string())]);
    let meta = ctx.block().load(I64, &meta_p);
    let meta_b = ctx.block().inttoptr(I64, &meta);
    let flags_p = ctx.block().gep(
        I8,
        &meta_b,
        &[(I64, &abi::OBJECT_META_FLAGS_OFFSET.to_string())],
    );
    let flags = ctx.block().load(I64, &flags_p);
    let state = ctx
        .block()
        .and(I64, &flags, &abi::OBJECT_META_STATE_FLAGS.to_string());
    let plain = ctx.block().icmp_eq(I64, &state, "0");
    then_or(ctx, &plain, miss_l, "forin.slot.tbl.attrs");
    // The attributes column starts `capacity` words into the columns.
    let apos = ctx.block().add(I64, &cap, &pos);
    let attrs_p = ctx.block().gep(I64, &cols, &[(I64, &apos)]);
    let attrs = ctx.block().load(I64, &attrs_p);
    let not_own = ctx
        .block()
        .and(I64, &attrs, &abi::OVERFLOW_ENTRY_NOT_OWN_DATA.to_string());
    let own = ctx.block().icmp_eq(I64, &not_own, "0");
    then_or(ctx, &own, miss_l, "forin.slot.tbl.value");
    let value_p = ctx.block().gep(DOUBLE, &cols, &[(I64, &pos)]);
    ctx.block().load(DOUBLE, &value_p)
}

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
    let tbl_b = ctx.new_block("forin.slot.table");
    let gen_b = ctx.new_block("forin.slot.generic");
    let join_b = ctx.new_block("forin.slot.join");
    let word_l = ctx.block_label(word_b);
    let hit_l = ctx.block_label(hit_b);
    let tbl_l = ctx.block_label(tbl_b);
    let gen_l = ctx.block_label(gen_b);
    let join_l = ctx.block_label(join_b);
    // A layout fact's miss is the generic read; every other fact first asks
    // the table arm (a table fact's low word is no layout word).
    ctx.block().cond_br(&on_slots, &word_l, &tbl_l);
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
    // ENUMDYN: a table fact's entry.
    ctx.current_block = tbl_b;
    let obj_tv = crate::expr::lower_expr(ctx, object)?;
    let key_v = crate::expr::lower_expr(ctx, index)?;
    let tbl_v = emit_table_read(ctx, &obj_tv, &fact, &i, &key_v, &gen_l);
    let tbl_end = ctx.block().label.clone();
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
            (tbl_v.as_str(), tbl_end.as_str()),
            (gen_v.as_str(), gen_end.as_str()),
        ],
    )))
}
