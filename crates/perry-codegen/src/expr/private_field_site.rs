//! #11791: a compiled instance private field access, `recv.#x` and
//! `recv.#x = v`, whose hit is one shape compare and the field's slot.
//!
//! A private field is an `ENTRY_PRIVATE` entry of its holder's key list
//! (#11791): its presence, its slot, the live inline bound and the slot's
//! representation lane are all facts of the receiver's ShapeId. The site owns
//! one word (`emit_private_site_cache`) that the runtime publishes on a miss
//! (`js_private_field_site_get` / `_set` -> `private_field_site_word`):
//!
//! ```text
//!   ShapeId (bits 0..32) | slot byte offset (bits 32..56) | F64 lane (bit 56)
//! ```
//!
//! and only when the field is a plain inline slot whose lane is `Any` or
//! `F64`. A hit is therefore the same proof the public class-field fast path
//! has (its ShapeId names the slot and the lane), so the read is one load and
//! the write is a raw double store into an `F64` lane (a non-finite or
//! non-Number value takes the miss, whose checked store generalizes the
//! lane), or a barriered store into an `Any` lane. The private brand check
//! needs one more test: the entry being in the shape is the field being
//! initialized, except in a class family, which lists the element as
//! optional and holds the hole in its slot until the definition fills it, so
//! a word hit takes the miss on a hole slot. A fresh evaluation of the class
//! template clears every hit through the template bit
//! (`emit_private_template_inert`).
//!
//! The miss is one runtime call that runs the brand check (which throws, or
//! publishes the word) and then the ordinary by-name access of the field's
//! storage key, which also resolves a fresh evaluation's storage.
//!
//! A receiver the facts prove to have the field needs none of this
//! (`expr::private_facts`): the access is the slot.
//!
//! Only `this` and plain local receivers take this path: the receiver is
//! evaluated once, before a write's right-hand side, and the brand check runs
//! after it, as `PrivateSet` does.
//!
//! Static fields use explicit PrivateGet/PrivateSet runtime entries instead:
//! the constructor identity must be checked on every access, and its private
//! slot may live in a function's own-property bag.

use super::wpfacts_access::K_NUM;
use crate::expr::write_barrier::TestedSlot;
use anyhow::Result;
use perry_hir::Expr;

use crate::nanbox::POINTER_MASK_I64;
use crate::types::{DOUBLE, I1, I8, I32, I64, PTR};

use super::logical_collections::{emit_private_site_cache, emit_private_template_inert};
use super::{FnCtx, emit_string_literal_global, lower_expr};

/// The word's `F64` lane bit (runtime `PRIVATE_FIELD_SITE_F64`, `1 << 56`).
const PRIVATE_FIELD_SITE_F64: &str = "72057594037927936";
/// The word's slot offset bits after `>> 32` (runtime `PRIVATE_FIELD_SITE_SLOT_MASK`).
const PRIVATE_FIELD_SITE_SLOT_MASK: &str = "16777215";
/// `POINTER_TAG + 0x10_0000`: with the unsigned compare below, "a POINTER
/// NaN-box above the native-handle band" in one test (as
/// `emit_private_site_guard`).
const POINTER_BAND_BIAS: &str = crate::expr::receiver_range::RECEIVER_BIAS_LITERAL;
const POINTER_BAND_SPAN: &str = crate::expr::receiver_range::RECEIVER_SPAN_LITERAL;

/// The parts of an instance private FIELD access this module compiles.
pub(crate) struct PrivateFieldSite<'e> {
    pub(super) receiver: &'e Expr,
    class_id: u32,
    field_name: &'e str,
    receiver_is_brand_owner: bool,
    pub(super) is_static: bool,
    static_final: Option<StaticFinal>,
}

/// The declaring class's completed static shape (#11791,
/// `codegen::static_private_class`): its id, the field's slot in it and
/// whether that slot is an `F64` lane. A receiver carrying the id has the
/// field there by the id's facts, with no site word to load.
#[derive(Clone, Copy)]
struct StaticFinal {
    id: crate::layout_ordinals::StaticWord,
    slot: u32,
    f64: bool,
}

/// `object` (the object of a `PropertyGet`/`PropertySet` of the private
/// storage key `property`) as an instance private field site of operation
/// `op` (0 read, 1 write), when its receiver is `this` or a local.
pub(crate) fn private_field_site<'e>(
    ctx: &FnCtx<'_>,
    object: &'e Expr,
    property: &str,
    op: u8,
) -> Option<PrivateFieldSite<'e>> {
    field_site(ctx, object, property, op)
        .filter(|site| site.is_static || matches!(site.receiver, Expr::This | Expr::LocalGet(_)))
}

/// [`private_field_site`] of any receiver, for a caller that evaluates it once.
fn field_site<'e>(
    ctx: &FnCtx<'_>,
    object: &'e Expr,
    property: &str,
    op: u8,
) -> Option<PrivateFieldSite<'e>> {
    let Expr::PrivateGuard {
        class_name,
        class_id,
        field_name,
        kind,
        op: guard_op,
        receiver_is_brand_owner,
        object: receiver,
    } = object
    else {
        return None;
    };
    if *kind != 0 || (*guard_op != op && *guard_op != op + 2) {
        return None;
    }
    let is_static = *guard_op >= 2;
    // Updates wrap the read guard inside the write guard. The explicit
    // static get/set calls perform those checks around ToNumeric themselves.
    let receiver = match receiver.as_ref() {
        Expr::PrivateGuard {
            class_id: read_class_id,
            field_name: read_name,
            kind: 0,
            op: 2,
            object,
            ..
        } if is_static && read_class_id == class_id && read_name == field_name => object.as_ref(),
        other => other,
    };
    // A scalar-replaced constructor has no heap `this`.
    if !is_static && !ctx.scalar_ctor_target.is_empty() {
        return None;
    }
    let class_id = if *class_id != 0 {
        *class_id
    } else {
        ctx.class_ids.get(class_name).copied().unwrap_or(0)
    };
    if class_id == 0 {
        return None;
    }
    let static_final = if is_static {
        None
    } else {
        crate::codegen::static_private_class::static_private_field_slot(ctx, class_name, property)
            .map(|(id, slot, f64)| StaticFinal { id, slot, f64 })
    };
    Some(PrivateFieldSite {
        receiver,
        class_id,
        field_name,
        receiver_is_brand_owner: *receiver_is_brand_owner,
        is_static,
        static_final,
    })
}

/// The callee `recv.#x` of a call whose value the call reads: a private field,
/// or a private accessor.
///
/// No by-name method lookup finds either one (PrivateGet, 7.3.30). The call
/// evaluates `recv` once, reads the value before the arguments
/// (EvaluateCall, 13.3.6.2) and calls it with `recv` as `this`.
pub(crate) enum PrivateCallee<'e> {
    Field(PrivateFieldSite<'e>, &'e str),
    Accessor { guard: &'e Expr, property: &'e str },
}

pub(crate) fn private_callee<'e>(ctx: &FnCtx<'_>, callee: &'e Expr) -> Option<PrivateCallee<'e>> {
    let Expr::PropertyGet {
        object, property, ..
    } = callee
    else {
        return None;
    };
    if let Some(site) = field_site(ctx, object, property, 0) {
        return Some(PrivateCallee::Field(site, property));
    }
    matches!(object.as_ref(), Expr::PrivateGuard { kind: 2..=4, .. }).then_some(
        PrivateCallee::Accessor {
            guard: object,
            property,
        },
    )
}

impl<'e> PrivateCallee<'e> {
    pub(crate) fn receiver(&self) -> &'e Expr {
        match self {
            Self::Field(site, _) => site.receiver,
            Self::Accessor {
                guard: Expr::PrivateGuard { object, .. },
                ..
            } => object,
            Self::Accessor { guard, .. } => guard,
        }
    }

    /// The callee's value, read off the evaluated receiver `obj`.
    pub(crate) fn read(&self, ctx: &mut FnCtx<'_>, obj: &str) -> Result<String> {
        match self {
            Self::Field(site, _) if site.is_static => lower_static_get_operands(ctx, site, obj),
            Self::Field(site, property) => lower_get_operands(ctx, site, obj, property),
            Self::Accessor { guard, property } => {
                if let Some(getter) = super::private_getter::direct_getter(ctx, guard) {
                    return super::private_getter::emit(ctx, &getter, obj, property);
                }
                let obj = super::logical_collections::emit_private_guard(ctx, guard, obj)?;
                Ok(emit_private_member_get(ctx, &obj, property))
            }
        }
    }
}

/// `recv.#m` / `recv.#g` off the guarded receiver `obj`, by the private
/// dispatch that the guard's member hint selects.
pub(super) fn emit_private_member_get(ctx: &mut FnCtx<'_>, obj: &str, property: &str) -> String {
    let key_idx = ctx.strings.intern(property);
    let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    let blk = ctx.block();
    let receiver_bits = blk.bitcast_double_to_i64(obj);
    let key = blk.load(DOUBLE, &key_global);
    let key_bits = blk.bitcast_double_to_i64(&key);
    let key_raw = blk.and(I64, &key_bits, POINTER_MASK_I64);
    blk.call(
        DOUBLE,
        "js_object_get_field_by_name_f64",
        &[(I64, &receiver_bits), (I64, &key_raw)],
    )
}

/// Where a hit's slot comes from: the completed static shape, or the site
/// word the runtime published.
enum SiteHit {
    Static(StaticFinal),
    Word(String),
}

struct Probe {
    payload: String,
    hits: Vec<(usize, SiteHit)>,
    miss_idx: usize,
}

/// The inline half shared by reads and writes: the receiver tests, then the
/// shape compared with the declaring class's completed static id (when there
/// is one) and with the site word. Returns each hit block with where its slot
/// comes from; the miss block is empty. Leaves no block current.
fn emit_site_probe(
    ctx: &mut FnCtx<'_>,
    obj: &str,
    class_id: u32,
    site: &str,
    static_final: Option<StaticFinal>,
) -> Probe {
    let shape_idx = ctx.new_block("pfield.shape");
    let miss_idx = ctx.new_cold_block("pfield.miss");
    let shape_l = ctx.block_label(shape_idx);
    let miss_l = ctx.block_label(miss_idx);
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(obj);
    let biased = blk.sub(I64, &bits, POINTER_BAND_BIAS);
    let in_range = blk.icmp_ult(I64, &biased, POINTER_BAND_SPAN);
    let inert = emit_private_template_inert(blk, class_id);
    let ready = blk.and(I1, &in_range, &inert);
    blk.cond_br(&ready, &shape_l, &miss_l);

    ctx.current_block = shape_idx;
    let blk = ctx.block();
    let payload = blk.add(
        I64,
        &biased,
        crate::expr::receiver_range::HANDLE_FLOOR_LITERAL,
    );
    let shape_addr = blk.add(I64, &payload, "4");
    let shape_ptr = blk.inttoptr(I64, &shape_addr);
    let shape = blk.load(I32, &shape_ptr);
    let mut hits = Vec::new();
    if let Some(sf) = static_final {
        let hit_idx = ctx.new_block("pfield.hit_final");
        let word_idx = ctx.new_block("pfield.word");
        let hit_l = ctx.block_label(hit_idx);
        let word_l = ctx.block_label(word_idx);
        let blk = ctx.block();
        let is_final = blk.icmp_eq(I32, &shape, &sf.id.to_string());
        blk.cond_br(&is_final, &hit_l, &word_l);
        hits.push((hit_idx, SiteHit::Static(sf)));
        ctx.current_block = word_idx;
    }
    let hit_idx = ctx.new_block("pfield.hit");
    let hit_l = ctx.block_label(hit_idx);
    let blk = ctx.block();
    let word = blk.load_atomic_monotonic(I64, site, 8);
    let primed = blk.icmp_ne(I64, &word, "0");
    let word_shape = blk.trunc(I64, &word, I32);
    let same = blk.icmp_eq(I32, &shape, &word_shape);
    let hit = blk.and(I1, &primed, &same);
    blk.cond_br(&hit, &hit_l, &miss_l);
    hits.push((hit_idx, SiteHit::Word(word)));
    Probe {
        payload,
        hits,
        miss_idx,
    }
}

/// The slot address a hit block reads or writes: the payload plus the slot's
/// byte offset, the static shape's key offset or the one the site word holds.
fn emit_slot_ptr(ctx: &mut FnCtx<'_>, hit: &SiteHit, payload: &str) -> String {
    let off = match hit {
        SiteHit::Static(sf) => {
            crate::target_layout::layout_key_off(ctx.target_triple, hit.form(), sf.slot).to_string()
        }
        SiteHit::Word(word) => {
            let blk = ctx.block();
            let off = blk.lshr(I64, word, "32");
            blk.and(I64, &off, PRIVATE_FIELD_SITE_SLOT_MASK)
        }
    };
    let blk = ctx.block();
    let obj_ptr = blk.inttoptr(I64, payload);
    blk.gep(I8, &obj_ptr, &[(I64, &off)])
}

/// A site word's element is present unless `slot_bits`, the slot's word, is
/// the hole: a class family lists its private elements as optional, and the
/// field's definition fills the slot (runtime `private_field_site_word`).
/// Branches to `miss_l` on the hole; leaves the present block current.
fn emit_present_check(ctx: &mut FnCtx<'_>, slot_bits: &str, miss_l: &str) {
    let present_idx = ctx.new_block("pfield.present");
    let present_l = ctx.block_label(present_idx);
    let blk = ctx.block();
    let is_hole = blk.icmp_eq(I64, slot_bits, crate::nanbox::TAG_HOLE_I64);
    blk.cond_br(&is_hole, miss_l, &present_l);
    ctx.current_block = present_idx;
}

/// The brand owner operand of the runtime miss, as the guard arm passes it.
/// A hit does not read it, and outside a method body it costs a runtime call.
fn lower_brand_owner(
    ctx: &mut FnCtx<'_>,
    site: &PrivateFieldSite<'_>,
    obj: &str,
) -> Result<String> {
    if site.receiver_is_brand_owner {
        Ok(obj.to_string())
    } else {
        Ok(super::this_super_call::load_private_brand_owner(ctx))
    }
}

fn storage_key_box(ctx: &mut FnCtx<'_>, property: &str) -> String {
    let key_idx = ctx.strings.intern(property);
    let key_global = format!("@{}", ctx.strings.entry(key_idx).handle_global);
    ctx.block().load(DOUBLE, &key_global)
}

pub(super) fn lower_static_get_operands(
    ctx: &mut FnCtx<'_>,
    site: &PrivateFieldSite<'_>,
    obj: &str,
) -> Result<String> {
    let brand_owner = lower_brand_owner(ctx, site, obj)?;
    let name_label = emit_string_literal_global(ctx, site.field_name);
    Ok(ctx.block().call(
        DOUBLE,
        "js_private_static_field_get",
        &[
            (DOUBLE, obj),
            (DOUBLE, &brand_owner),
            (I32, &site.class_id.to_string()),
            (PTR, &name_label),
            (I32, &site.field_name.len().to_string()),
        ],
    ))
}

/// `recv.#x`.
pub(crate) fn lower_get(
    ctx: &mut FnCtx<'_>,
    site: PrivateFieldSite<'_>,
    property: &str,
) -> Result<String> {
    if site.is_static {
        let (vals, group) = crate::lower_call::lower_operand_list_rooted(ctx, &[site.receiver])?;
        let obj = &vals[0];
        let result = lower_static_get_operands(ctx, &site, obj)?;
        group.release(ctx);
        return Ok(result);
    }
    let obj = lower_expr(ctx, site.receiver)?;
    lower_get_operands(ctx, &site, &obj, property)
}

/// `recv.#x` of an instance field off the evaluated receiver `obj`.
fn lower_get_operands(
    ctx: &mut FnCtx<'_>,
    site: &PrivateFieldSite<'_>,
    obj: &str,
    property: &str,
) -> Result<String> {
    let name_label = emit_string_literal_global(ctx, site.field_name);
    let cache = emit_private_site_cache(ctx, 1);
    let probe = emit_site_probe(ctx, obj, site.class_id, &cache, site.static_final);
    let join_idx = ctx.new_block("pfield.join");
    let join_l = ctx.block_label(join_idx);

    let miss_l = ctx.block_label(probe.miss_idx);
    let mut incoming: Vec<(String, String)> = Vec::new();
    for (hit_idx, hit) in &probe.hits {
        ctx.current_block = *hit_idx;
        let slot_ptr = emit_slot_ptr(ctx, hit, &probe.payload);
        let value = ctx.block().load(DOUBLE, &slot_ptr);
        if matches!(hit, SiteHit::Word(_)) {
            let bits = ctx.block().bitcast_double_to_i64(&value);
            emit_present_check(ctx, &bits, &miss_l);
        }
        incoming.push((value, ctx.block_label(ctx.current_block)));
        ctx.block().br(&join_l);
    }

    ctx.current_block = probe.miss_idx;
    let brand_owner = lower_brand_owner(ctx, site, obj)?;
    let key = storage_key_box(ctx, property);
    let miss_val = ctx.block().call(
        DOUBLE,
        "js_private_field_site_get",
        &[
            (DOUBLE, obj),
            (DOUBLE, &brand_owner),
            (I32, &site.class_id.to_string()),
            (PTR, &name_label),
            (I32, &site.field_name.len().to_string()),
            (PTR, &cache),
            (DOUBLE, &key),
        ],
    );
    incoming.push((miss_val, ctx.block_label(ctx.current_block)));
    ctx.block().br(&join_l);

    ctx.current_block = join_idx;
    let incoming: Vec<(&str, &str)> = incoming
        .iter()
        .map(|(v, l)| (v.as_str(), l.as_str()))
        .collect();
    Ok(ctx.block().phi(DOUBLE, &incoming))
}

/// `recv.#x = value`. Returns the assigned value.
pub(crate) fn lower_set(
    ctx: &mut FnCtx<'_>,
    site: PrivateFieldSite<'_>,
    guard: &Expr,
    property: &str,
    value: &Expr,
) -> Result<String> {
    let proof =
        super::private_facts::prove(ctx, guard, property, super::wpfacts_access::Access::Set);
    // The receiver is live across the value's lowering, which is arbitrary
    // user code: root both, as the class-field store does for these
    // receivers (`with_class_store_operands`).
    let operands: [&Expr; 2] = [site.receiver, value];
    let (vals, group) = crate::lower_call::lower_operand_list_rooted(ctx, &operands)?;
    let obj = vals[0].clone();
    let val = vals[1].clone();
    let result = match proof {
        Some(p) if p.kind_mask == K_NUM || p.kind_mask & K_NUM == 0 => {
            lower_proven_set(ctx, &site, property, value, &obj, &val, &p)
        }
        // The lane of a field that holds Numbers and other values is the
        // object's own: the site asks its shape.
        _ => lower_set_operands(ctx, &site, property, value, &obj, &val),
    };
    group.release(ctx);
    result
}

/// `obj.#x = val` where every receiver has the field at one slot. A slot that
/// only ever holds Numbers may be an `F64` lane, which takes a finite double;
/// one that never holds a Number is an `Any` lane.
fn lower_proven_set(
    ctx: &mut FnCtx<'_>,
    site: &PrivateFieldSite<'_>,
    property: &str,
    value: &Expr,
    obj: &str,
    val: &str,
    proof: &super::wpfacts_access::FieldProof,
) -> Result<String> {
    let slot_ptr = super::wpfacts_access::emit_proof_slot_ptr(ctx, obj, proof);
    let join_idx = ctx.new_block("pfield.join");
    let join_l = ctx.block_label(join_idx);
    if proof.kind_mask != K_NUM {
        if proof.slot_pointer_free() {
            // GC_STORE_AUDIT(POINTER_FREE): the facts know every value the
            // program stores into the slot, and none is a heap pointer.
            ctx.block().store(DOUBLE, val, &slot_ptr);
            ctx.block().br(&join_l);
        } else {
            let stored = if super::expr_produces_non_pointer_bits_by_construction(ctx, value) {
                super::StoredValue::NonPointer
            } else {
                proof.stored_value()
            };
            emit_boxed_store(ctx, obj, val, &slot_ptr, stored, &join_l);
        }
        ctx.current_block = join_idx;
        return Ok(val.to_string());
    }
    let miss_idx = ctx.new_cold_block("pfield.miss");
    let miss_l = ctx.block_label(miss_idx);
    let stored = emit_raw_store(ctx, val, &slot_ptr, &miss_l, &join_l);
    ctx.current_block = miss_idx;
    let cache = emit_private_site_cache(ctx, 1);
    let miss_val = emit_set_miss(ctx, site, property, obj, val, &cache)?;
    let miss_end = ctx.block_label(ctx.current_block);
    ctx.block().br(&join_l);
    ctx.current_block = join_idx;
    Ok(ctx
        .block()
        .phi(DOUBLE, &[(val, &stored), (&miss_val, &miss_end)]))
}

/// The runtime's complete store: the brand check, then the field.
fn emit_set_miss(
    ctx: &mut FnCtx<'_>,
    site: &PrivateFieldSite<'_>,
    property: &str,
    obj: &str,
    val: &str,
    cache: &str,
) -> Result<String> {
    let name_label = emit_string_literal_global(ctx, site.field_name);
    let brand_owner = lower_brand_owner(ctx, site, obj)?;
    let key = storage_key_box(ctx, property);
    Ok(ctx.block().call(
        DOUBLE,
        "js_private_field_site_set",
        &[
            (DOUBLE, obj),
            (DOUBLE, &brand_owner),
            (I32, &site.class_id.to_string()),
            (PTR, &name_label),
            (I32, &site.field_name.len().to_string()),
            (PTR, cache),
            (DOUBLE, &key),
            (DOUBLE, val),
        ],
    ))
}

/// Store into an `F64` lane: a plain finite double only; anything else is the
/// miss, whose checked store keeps the lane or generalizes it. Returns the
/// storing block's label.
fn emit_raw_store(
    ctx: &mut FnCtx<'_>,
    val: &str,
    slot_ptr: &str,
    miss_l: &str,
    join_l: &str,
) -> String {
    let store_idx = ctx.new_block("pfield.set.raw_store");
    let store_l = ctx.block_label(store_idx);
    {
        let blk = ctx.block();
        let val_bits = blk.bitcast_double_to_i64(val);
        let finite =
            super::class_field_inline_guard::emit_plain_finite_number_check(blk, &val_bits);
        blk.cond_br(&finite, &store_l, miss_l);
    }
    ctx.current_block = store_idx;
    let blk = ctx.block();
    // GC_STORE_AUDIT(POINTER_FREE): the plain-finite test proved a genuine
    // unboxed double, never a NaN-boxed heap pointer.
    blk.store(DOUBLE, val, slot_ptr);
    blk.br(join_l);
    store_l
}

/// Store into an `Any` lane: the ordinary barriered JSValue slot store.
/// Returns the label of the block that branches to the join.
fn emit_boxed_store(
    ctx: &mut FnCtx<'_>,
    obj: &str,
    val: &str,
    slot_ptr: &str,
    stored: super::StoredValue,
    join_l: &str,
) -> String {
    let (obj_bits, obj_handle, slot_addr) = {
        let blk = ctx.block();
        let obj_bits = blk.bitcast_double_to_i64(obj);
        let obj_handle = blk.and(I64, &obj_bits, POINTER_MASK_I64);
        let slot_addr = blk.ptrtoint(slot_ptr, I64);
        (obj_bits, obj_handle, slot_addr)
    };
    super::emit_jsvalue_slot_store_value_tested(
        ctx,
        slot_ptr,
        val,
        TestedSlot {
            layout_parent_bits: &obj_handle,
            barrier_parent_bits: &obj_bits,
            slot_addr: &slot_addr,
            write_barrier_needed: true,
        },
        "private_field_set",
        stored,
    );
    let end = ctx.block_label(ctx.current_block);
    ctx.block().br(join_l);
    end
}

pub(super) fn lower_set_operands(
    ctx: &mut FnCtx<'_>,
    site: &PrivateFieldSite<'_>,
    property: &str,
    value: &Expr,
    obj: &str,
    val: &str,
) -> Result<String> {
    if site.is_static {
        let name_label = emit_string_literal_global(ctx, site.field_name);
        let brand_owner = lower_brand_owner(ctx, site, obj)?;
        return Ok(ctx.block().call(
            DOUBLE,
            "js_private_static_field_set",
            &[
                (DOUBLE, obj),
                (DOUBLE, &brand_owner),
                (I32, &site.class_id.to_string()),
                (PTR, &name_label),
                (I32, &site.field_name.len().to_string()),
                (DOUBLE, val),
            ],
        ));
    }
    let cache = emit_private_site_cache(ctx, 1);
    // An overwrite of the field: a non-pointer value still drops the slot's
    // old word (the SATB arm).
    let value_kind = super::StoredValue::of_value(
        super::expr_produces_non_pointer_bits_by_construction(ctx, value),
    );
    let probe = emit_site_probe(ctx, obj, site.class_id, &cache, site.static_final);
    let miss_l = ctx.block_label(probe.miss_idx);
    let join_idx = ctx.new_block("pfield.join");
    let join_l = ctx.block_label(join_idx);

    let mut stored: Vec<String> = Vec::new();
    for (hit_idx, hit) in &probe.hits {
        ctx.current_block = *hit_idx;
        let slot_ptr = emit_slot_ptr(ctx, hit, &probe.payload);
        match hit {
            SiteHit::Static(sf) if sf.f64 => {
                stored.push(emit_raw_store(ctx, val, &slot_ptr, &miss_l, &join_l));
            }
            SiteHit::Static(_) => {
                stored.push(emit_boxed_store(
                    ctx, obj, val, &slot_ptr, value_kind, &join_l,
                ));
            }
            SiteHit::Word(word) => {
                let bits = ctx.block().load(I64, &slot_ptr);
                emit_present_check(ctx, &bits, &miss_l);
                let raw_idx = ctx.new_block("pfield.set.raw");
                let boxed_idx = ctx.new_block("pfield.set.boxed");
                let raw_l = ctx.block_label(raw_idx);
                let boxed_l = ctx.block_label(boxed_idx);
                {
                    let blk = ctx.block();
                    let lane = blk.and(I64, word, PRIVATE_FIELD_SITE_F64);
                    let is_f64 = blk.icmp_ne(I64, &lane, "0");
                    blk.cond_br(&is_f64, &raw_l, &boxed_l);
                }
                ctx.current_block = raw_idx;
                stored.push(emit_raw_store(ctx, val, &slot_ptr, &miss_l, &join_l));
                ctx.current_block = boxed_idx;
                stored.push(emit_boxed_store(
                    ctx, obj, val, &slot_ptr, value_kind, &join_l,
                ));
            }
        }
    }

    ctx.current_block = probe.miss_idx;
    let miss_val = emit_set_miss(ctx, site, property, obj, val, &cache)?;
    let miss_end = ctx.block_label(ctx.current_block);
    ctx.block().br(&join_l);

    ctx.current_block = join_idx;
    let mut incoming: Vec<(&str, &str)> = stored.iter().map(|l| (val, l.as_str())).collect();
    incoming.push((&miss_val, &miss_end));
    Ok(ctx.block().phi(DOUBLE, &incoming))
}

impl StaticFinal {
    /// The header form predicted for the completed static shape.
    fn form(&self) -> crate::target_layout::HeaderForm {
        crate::target_layout::HeaderForm::Meta
    }
}

impl SiteHit {
    /// The header form predicted for the objects this record describes (`HeaderForm`:
    /// every ordinary object has the meta word today). Sites take their slot base
    /// from here, never from the type byte.
    fn form(&self) -> crate::target_layout::HeaderForm {
        match self {
            SiteHit::Static(s) => s.form(),
            // The runtime-published site word names its own layout; the
            // form is the class's, whose instances all have the meta word.
            SiteHit::Word(_) => crate::target_layout::HeaderForm::Meta,
        }
    }
}
