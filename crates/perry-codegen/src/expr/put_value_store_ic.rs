//! The static-key store `o.k = v` (object model step 5, phase 2,
//! `OBJECT_MODEL_2026-10-13.md` §3.7): the 2c colour-slot arm, then the
//! store probe and the complete `[[Set]]`. The site holds no state.
//!
//! Every static-key, same-receiver store that no earlier specialisation took
//! (class field, POD record, scalar-replaced local, array index or length)
//! reaches [`emit_static_store_ic`], whatever its right-hand side:
//!
//! ```text
//!   [colour slot arm, `expr/layout_read.rs`: the inline store]
//!   perry_store_or_put(dir, obj, key, hash, v, strict)
//!        (the store probe: an own plain writable data slot or overflow
//!        entry, one barriered store; else the complete `[[Set]]`: the chain
//!        walk for setters and non-writables, the key add)
//! ```
//!
//! Only the arm's store and its value test sit at the site. The GC
//! obligations of a pointer-carrying value (string alias demotion, the
//! write barrier and its parent gate) are one out-of-line call
//! (`js_slot_store_obligations`), and the probe and `[[Set]]` one more.
//!
//! # Evaluation order: the RHS may collect, so the receiver is read after it
//!
//! The caller evaluates the target FIRST (the reference is evaluated before
//! the value, ECMA-262 §13.15.2), keeps it in an operand root across the RHS
//! (`with_operands_rooted_across`), and hands this emitter the value RE-READ
//! from that root after the RHS. Nothing between that re-read and the probe's
//! store can collect, so the receiver the probe reads is the CURRENT one.

use crate::types::{DOUBLE, I32, I64, PTR};

use super::FnCtx;
use super::write_barrier::{emit_may_carry_heap_pointer_check, emit_satb_marking_check};

/// The stored value and its receiver.
#[derive(Clone, Copy)]
pub(crate) struct IcStoredValue<'a> {
    pub(crate) value_double: &'a str,
    pub(crate) value_bits: &'a str,
    pub(crate) strict: bool,
    pub(crate) value_is_scalar: bool,
    pub(crate) this_receiver: bool,
}

/// Emit the static-key store. `obj_box` is the receiver RE-READ after the
/// RHS; `value_double` is the stored value and `value_bits` the same value as
/// the caller lowered it to i64 (used only to recognise an SSA constant).
/// Returns the assignment's value. A nullish receiver fails the probe, and
/// `js_put_value_set` throws its TypeError.
pub(crate) fn emit_static_store_ic(
    ctx: &mut FnCtx<'_>,
    obj_box: &str,
    property: &str,
    IcStoredValue {
        value_double,
        value_bits,
        strict,
        value_is_scalar,
        this_receiver,
    }: IcStoredValue<'_>,
    run: Option<&crate::expr::layout_read::RunArm>,
    receiver: Option<crate::expr::layout_read::RunReceiver>,
) -> String {
    // Object model step 5 (case 2c): a coloured key's store through any
    // receiver writes the colour slot when the receiver's layout admits it
    // (`expr/layout_read.rs`); every miss is the site below.
    let bits = ctx.block().bitcast_double_to_i64(obj_box);
    // Step 2c (A): a constructor key's initializing store through `this`.
    let init = if this_receiver {
        crate::expr::layout_read::begin_family_init_store(
            ctx,
            &bits,
            value_double,
            value_bits,
            value_is_scalar,
            run,
        )
    } else {
        None
    };
    let arm = crate::expr::layout_read::begin_store(
        ctx,
        &bits,
        property,
        value_double,
        value_bits,
        value_is_scalar,
        receiver,
    );
    // A 2c store is a run member (an overwrite on its hit, the
    // site's call on its miss); a family init store may add a key.
    let member = arm.is_some() && init.is_none();
    let value = emit_static_store_ic_site(ctx, obj_box, property, value_double, strict);
    let value = match arm {
        Some(arm) => crate::expr::layout_read::finish_store(ctx, arm, value_double, &value),
        None => value,
    };
    let value = match init {
        Some(init) => crate::expr::layout_read::finish_store(ctx, init, value_double, &value),
        None => value,
    };
    ctx.recv_run_store_member = member;
    value
}

/// [`emit_static_store_ic`]'s ordinary site: one call,
/// `perry_store_or_put` (the store probe, an own plain writable data slot or
/// overflow entry with one barriered store, else the complete strict-aware
/// `[[Set]]`: the chain walk for setters and non-writables, the key add).
/// It may collect, so it is the site's one statepoint. The site holds no
/// state.
fn emit_static_store_ic_site(
    ctx: &mut FnCtx<'_>,
    obj_box: &str,
    property: &str,
    value_double: &str,
    strict: bool,
) -> String {
    let (dir, key_bits, hash) = crate::expr::method_site::emit_site_key(ctx, property);
    let obj_bits = ctx.block().bitcast_double_to_i64(obj_box);
    let _probe_decision = crate::fallback_diag::decision(
        "static store has no consumed fixed-slot proof; runtime layout/presence check required",
        "receiver layout/slot presence/store admission",
    );
    let strict_i32 = if strict { "1" } else { "0" };
    ctx.block().call(
        DOUBLE,
        "perry_store_or_put",
        &[
            (PTR, &dir),
            (I64, &obj_bits),
            (I64, &key_bits),
            (I64, &hash),
            (DOUBLE, value_double),
            (I32, strict_i32),
        ],
    )
}

/// What the bookkeeping has to do for a store, and where a marking store goes.
#[derive(Clone, Copy)]
pub(crate) struct IcStore<'a> {
    pub(crate) value_is_scalar: bool,
    pub(crate) site: Option<&'a str>,
    pub(crate) store: crate::expr::SlotStore,
}

/// The GC obligations of an object slot store, emitted BEFORE the store
/// (GCCONC slice 3: the runtime entry logs the word the slot still holds, the
/// SATB half of the barrier). On return `ctx.current_block` is
/// `<stem>.gc_bookkeeping.done`, which every path reaches: the caller stores
/// there, unconditionally.
///
/// A value that may carry a heap pointer (the `emit_may_carry_heap_pointer_check`
/// superset of the runtime's own test) takes ONE out-of-line call,
/// `js_slot_store_obligations` (the write barrier behind its parent gate, a GC
/// leaf). Any other value can still drop a
/// pointer the snapshot holds, so its arm tests the marking byte
/// (`<stem>.satb_numeric`, the owner-approved +2 instructions while no cycle
/// marks). A value proven scalar at compile time (`value_is_scalar`, or an
/// LLVM constant) has only that arm, labelled `<stem>.satb_scalar`. Object
/// layout is a ShapeId fact, so no address-keyed layout note is emitted.
///
/// While a cycle marks, the arm leaves for `site` when the caller has one (a
/// layout store's miss: the complete store, whose runtime slot store logs the
/// word it drops), else for the out-of-line call. With a site, a value that
/// carries no pointer reaches no call on the hit path at all, so the hit
/// keeps the registers and addressing of a store with no SATB arm and pays
/// the compare and the branch only (GCCONC slice 3, phase 4 (viii)).
///
/// `SlotStore::Init` (R-FIELD-HOLE: a base class's field definition on the
/// instance its `new` just allocated, `layout_read::RunArm::from_birth`)
/// overwrites the hole its birth wrote: it drops nothing the snapshot holds,
/// so it has no marking arm. A scalar emits nothing; a value that may carry a
/// pointer keeps the obligations call (remembering), and its
/// non-pointer edge goes straight to the store.
pub(crate) fn emit_static_store_ic_bookkeeping(
    ctx: &mut FnCtx<'_>,
    handle: &str,
    slot_ptr: &str,
    value_double: &str,
    value_bits_hint: &str,
    stem: &str,
    IcStore {
        value_is_scalar,
        site,
        store,
    }: IcStore<'_>,
) {
    let scalar = value_is_scalar
        || constant_double_bits(value_double)
            .or_else(|| constant_i64_bits(value_bits_hint))
            .is_some();
    let barriers = crate::codegen::write_barriers_enabled();
    let init = store == crate::expr::SlotStore::Init;
    // `PERRY_WRITE_BARRIERS=0` emits none.
    if !barriers || (scalar && init) {
        return;
    }
    // A scalar with a site never reaches the out-of-line call.
    let book_idx =
        (!(scalar && site.is_some())).then(|| ctx.new_block(&format!("{stem}.gc_bookkeeping")));
    let done_idx = ctx.new_block(&format!("{stem}.gc_bookkeeping.done"));
    let arm_idx = (!init).then(|| {
        let arm = if scalar {
            "satb_scalar"
        } else {
            "satb_numeric"
        };
        ctx.new_block(&format!("{stem}.{arm}"))
    });
    let book_label = book_idx.map(|idx| ctx.block_label(idx));
    let done_label = ctx.block_label(done_idx);
    let not_pointer_label = arm_idx.map_or(done_label.clone(), |idx| ctx.block_label(idx));
    let value_bits = ctx.block().bitcast_double_to_i64(value_double);
    {
        let blk = ctx.block();
        if scalar {
            blk.br(&not_pointer_label);
        } else {
            let may_carry_pointer = emit_may_carry_heap_pointer_check(blk, &value_bits);
            let book_label = book_label
                .as_deref()
                .expect("a non-scalar store has the call");
            blk.cond_br(&may_carry_pointer, book_label, &not_pointer_label);
        }
    }
    if let Some(arm_idx) = arm_idx {
        ctx.current_block = arm_idx;
        let blk = ctx.block();
        let marking = emit_satb_marking_check(blk);
        let marking_exit = site
            .or(book_label.as_deref())
            .expect("the marking arm has a site or the call");
        blk.cond_br(&marking, marking_exit, &done_label);
    }
    let Some(book_idx) = book_idx else {
        ctx.current_block = done_idx;
        return;
    };
    ctx.current_block = book_idx;
    {
        let blk = ctx.block();
        let slot_addr = blk.ptrtoint(slot_ptr, I64);
        // The caller's layout test proved `handle` a live, non-forwarded
        // GC_TYPE_OBJECT, the helper's validated-parent contract.
        blk.call_void(
            "js_slot_store_obligations",
            &[(I64, handle), (I64, &slot_addr), (I64, &value_bits)],
        );
        blk.br(&done_label);
    }
    ctx.current_block = done_idx;
}

/// Bits of `value` when it is an LLVM double constant as the IR builder spells
/// one (`nanbox::double_literal`: a decimal, or `0x…` for a non-finite /
/// NaN-boxed pattern).
fn constant_double_bits(value: &str) -> Option<u64> {
    if let Some(hex) = value.strip_prefix("0x") {
        return u64::from_str_radix(hex, 16).ok();
    }
    let first = value.as_bytes().first()?;
    if !(first.is_ascii_digit() || *first == b'-') {
        return None;
    }
    value.parse::<f64>().ok().map(f64::to_bits)
}

/// Bits of `value` when it is an i64 literal (the native lowering's form of a
/// constant JSValue).
fn constant_i64_bits(value: &str) -> Option<u64> {
    let first = value.as_bytes().first()?;
    if !(first.is_ascii_digit() || *first == b'-') {
        return None;
    }
    value.parse::<i64>().ok().map(|v| v as u64)
}
