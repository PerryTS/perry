//! Check mode for wpfacts' `Rep::Arr` (DESIGN-p4l1 §2.1-2.6 and §5.1,
//! PR-B).
//!
//! A local the facts give `FactsRep::Arr(r)` holds only plain program
//! Arrays: for its whole life each is a `GC_TYPE_ARRAY` (never a lazy JSON
//! header) with `length >= r.floor` and `capacity >= r.floor`; with
//! `r.fixed` its storage never grows, so its header is never forwarded;
//! with `r.dense` no index below `r.floor` is a hole; and every element is
//! of `r.elem`. PR-B has no consumer: the slot keeps its Boxed word and
//! every read its tier. Under `PERRY_VERIFY_FACTS=1` an element read `x[k]`
//! of such a local first tests the claim on the receiver, and on the slot
//! the key names when the key is an integer below the length and the
//! capacity. A miss reports the false proof and exits 86
//! (`Fact::ArrayRep`).
//!
//! The receiver and the key are evaluated again for the test, so only a
//! local receiver and a local or literal key are tested. A local the
//! codegen keeps in scalar slots (a scalar-replaced literal, an array row
//! alias) holds no array word and is not tested. A forwarded header of a
//! non-`fixed` array is legal (growth forwards it) and its stale fields are
//! not tested.
//!
//! PR-C2 (`proven_array`, the rep-keyed tier) consumes the claim. Its reads
//! are tested again where they load (`witness_read`), on the values they
//! load with: the claim above, that the elements start at the front of the
//! allocation when the tier addresses them there (`floor > 0`), that no
//! element has a descriptor, that an in-floor key is below the floor, and
//! that a slot past the length is a hole (the bound is the capacity).
//!
//! **The read's own value claim** (`claimed_number`). The facts may prove
//! the value of one read a Number that is never `undefined`
//! (`ElisionFacts::number_element_reads`): the element of a for-of walk
//! over an Array that never holds a hole (wpfacts `Model::hole`), a key
//! below the whole-life floor. The tiers themselves need no such claim (a
//! hole or a key past the end takes their cold read), but what the read
//! feeds does: the binding's representation, a typed argument, a compare
//! that drops its `undefined` arm. A hole read there converts silently
//! (`ToInt32(undefined)` is `0`). So both witnesses test it where the slot
//! is read: the key is an index below the length and the capacity, the slot
//! is no hole, and it holds a Number. Negative control
//! `PERRY_FACTS_SABOTAGE=nohole` (wpfacts: no Array ever holds a hole).

use anyhow::Result;
use perry_hir::Expr;

use super::guarded_array::{
    emit_array_guard_word, HEAP_POINTER_BAND_BASE_I64, HEAP_POINTER_BAND_SPAN_I64,
};
use super::{branch, FnCtx};
use crate::codegen::{FactsArrRep, FactsElemRep, FactsRep};
use crate::nanbox::{POINTER_MASK_I64, TAG_HOLE_I64};
use crate::types::{DOUBLE, I1, I32, I64, I8};

/// `perry_abi::GC_TYPE_ARRAY` in the header word's low byte.
const TYPE_MASK_I32: &str = "255";
/// `perry_abi::GC_FLAG_FORWARDED` in the header word's second byte.
const FORWARDED_I32: &str = "32768";
/// The top 16 bits of the singleton specials (`TAG_UNDEFINED` .. `TAG_HOLE`).
const SPECIAL_TAG16_I64: &str = "32764"; // 0x7FFC

/// Emit the witness for `expr` (an `IndexGet`) when check mode is on and the
/// facts give its local receiver `Arr`.
pub(crate) fn witness(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<()> {
    if !crate::verify_facts::enabled() || ctx.wpfacts_off {
        return Ok(());
    }
    let (Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. }) = expr
    else {
        return Ok(());
    };
    let Expr::LocalGet(id) = object.as_ref() else {
        return Ok(());
    };
    if ctx.scalar_replaced_arrays.contains_key(id)
        || ctx.array_row_aliases.contains_key(id)
        || ctx.scalar_replaced.contains_key(id)
    {
        return Ok(());
    }
    let Some(FactsRep::Arr(r)) = crate::codegen::facts_rep::local(ctx, *id) else {
        return Ok(());
    };
    let keyed = matches!(
        index.as_ref(),
        Expr::LocalGet(_) | Expr::Integer(_) | Expr::Number(_)
    );
    crate::verify_facts::covered(
        crate::verify_facts::Fact::ArrayRep,
        || serde_json::json!({ "local": id, "floor": r.floor }),
    );
    let recv = super::lower_expr(ctx, object)?;
    let key = if keyed {
        Some(super::lower_expr(ctx, index)?)
    } else {
        None
    };
    let claimed = claimed_number(ctx, expr);
    emit(
        ctx,
        &recv,
        key.as_deref(),
        r,
        claimed,
        &format!("local {id}"),
    );
    Ok(())
}

/// The facts prove the value of the read `expr` a Number that is never
/// `undefined` (module docs, the read's own value claim).
pub(crate) fn claimed_number(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    let Expr::IndexGet { element_offset, .. } = expr else {
        return false;
    };
    crate::expr::facts_canonical::element(ctx, *element_offset)
        == Some(crate::expr::facts_canonical::Num::Number)
}

/// Check mode at a field read the facts give `Arr(r)` (DESIGN-p4l1 §5.1,
/// PR-C3): the claim on the word `value` the read loaded. `what` names the
/// field for the report.
pub(crate) fn witness_value(ctx: &mut FnCtx<'_>, value: &str, r: FactsArrRep, what: &str) {
    crate::verify_facts::covered(
        crate::verify_facts::Fact::ArrayRep,
        || serde_json::json!({ "field": what, "floor": r.floor }),
    );
    emit(ctx, value, None, r, false, what);
}

/// The tests of `witness` on the lowered receiver `recv` and key `key`.
/// `claimed`: the read's value is a proven Number, never `undefined`
/// (`claimed_number`), so the key names a present slot that holds one.
fn emit(
    ctx: &mut FnCtx<'_>,
    recv: &str,
    key: Option<&str>,
    r: FactsArrRep,
    claimed: bool,
    what: &str,
) {
    let miss = ctx.new_cold_block("arr_rep.verify_miss");
    let next = ctx.new_block("arr_rep.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    crate::verify_facts::tick(ctx);
    // A pointer into the heap band.
    let bits = ctx.block().bitcast_double_to_i64(recv);
    let offset = ctx.block().sub(I64, &bits, HEAP_POINTER_BAND_BASE_I64);
    let heap = ctx
        .block()
        .icmp_ult(I64, &offset, HEAP_POINTER_BAND_SPAN_I64);
    branch(ctx, &heap, "arr_rep.header", &miss_l);
    // Plain: an ordinary Array header, not a lazy one.
    let handle = ctx.block().and(I64, &bits, POINTER_MASK_I64);
    let word = emit_array_guard_word(ctx.block(), &handle);
    let ty = ctx.block().and(I32, &word, TYPE_MASK_I32);
    let array = crate::target_layout::emit_gc_type_is_array(ctx.block(), I32, &ty);
    branch(ctx, &array, "arr_rep.forwarding", &miss_l);
    // Fixed: never forwarded. Otherwise a forwarded header ends the test.
    let fwd_bit = ctx.block().and(I32, &word, FORWARDED_I32);
    let live = ctx.block().icmp_eq(I32, &fwd_bit, "0");
    if r.unmoved() {
        branch(ctx, &live, "arr_rep.extent", &miss_l);
    } else {
        branch(ctx, &live, "arr_rep.extent", &next_l);
    }
    // The floor: length and capacity.
    let ptr = ctx.block().inttoptr(I64, &handle);
    let length = ctx.block().load(I32, &ptr);
    let cap_ptr = ctx.block().gep(I8, &ptr, &[(I64, "4")]);
    let capacity = ctx.block().load(I32, &cap_ptr);
    let floor = r.floor.to_string();
    let long = ctx.block().icmp_uge(I32, &length, &floor);
    let backed = ctx.block().icmp_uge(I32, &capacity, &floor);
    let extent = ctx.block().and(I1, &long, &backed);
    let Some(key) = key else {
        ctx.block().cond_br(&extent, &next_l, &miss_l);
        finish(ctx, miss, next, recv, r, what);
        return;
    };
    branch(ctx, &extent, "arr_rep.key", &miss_l);
    // The key names a slot when it is an integer below length and capacity.
    let fits = ctx.block().icmp_ult(I32, &length, &capacity);
    let bound = ctx.block().select(I1, &fits, I32, &length, &capacity);
    let bound_f = ctx.block().uitofp(I32, &bound, DOUBLE);
    let low = ctx.block().fcmp("oge", key, "0.0");
    let high = ctx.block().fcmp("olt", key, &bound_f);
    let inside = ctx.block().and(I1, &low, &high);
    // A key that names no slot reads `undefined`, which a claimed read
    // never yields.
    let no_slot_l = if claimed { &miss_l } else { &next_l };
    branch(ctx, &inside, "arr_rep.integral", no_slot_l);
    let idx = ctx.block().fptosi(DOUBLE, key, I32);
    let back = ctx.block().sitofp(I32, &idx, DOUBLE);
    let exact = ctx.block().fcmp("oeq", &back, key);
    branch(ctx, &exact, "arr_rep.slot", no_slot_l);
    let addr = ctx
        .block()
        .array_element_addr_with_capacity(&handle, &capacity, &idx);
    let slot = ctx.block().inttoptr(I64, &addr);
    let raw = ctx.block().load(I64, &slot);
    let hole = ctx.block().icmp_eq(I64, &raw, TAG_HOLE_I64);
    if r.dense {
        // Dense: an index below the floor is no hole.
        let below = ctx.block().icmp_ult(I32, &idx, &floor);
        let bad = ctx.block().and(I1, &below, &hole);
        let good = ctx.block().xor(I1, &bad, "true");
        branch(ctx, &good, "arr_rep.elem", &miss_l);
    }
    // A hole holds no element; any other slot is of `r.elem`. A claimed
    // read meets no hole, and its slot holds a Number.
    let present = ctx.block().xor(I1, &hole, "true");
    branch(ctx, &present, "arr_rep.elem_kind", no_slot_l);
    let elem = if claimed && r.elem == FactsElemRep::Boxed {
        FactsElemRep::F64
    } else {
        r.elem
    };
    elem_test(ctx, &raw, r, elem, &next_l, &miss_l);
    finish(ctx, miss, next, recv, r, what);
}

/// Check mode at the rep-keyed tier: what the read `recv[idx]` (`idx` an
/// i32) leans on (module docs). The rep-keyed store (`expr::index_set_rep`)
/// leans on the same claim and tests it here before it writes.
///
/// `claimed`: the read's value is a proven Number, never `undefined`
/// (module docs): the key is below the length and the capacity, and the
/// slot is no hole, whatever the floor says.
pub(in crate::expr) fn witness_read(
    ctx: &mut FnCtx<'_>,
    recv: &str,
    idx: &str,
    read: super::proven_array::RepRead,
    numeric: bool,
    claimed: bool,
) {
    let r = read.rep;
    crate::verify_facts::covered(
        crate::verify_facts::Fact::ArrayRep,
        || serde_json::json!({ "receiver": read.receiver.label(), "floor": r.floor, "read": true }),
    );
    let miss = ctx.new_cold_block("arep.verify_miss");
    let next = ctx.new_block("arep.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    crate::verify_facts::tick(ctx);
    let bits = ctx.block().bitcast_double_to_i64(recv);
    let offset = ctx.block().sub(I64, &bits, HEAP_POINTER_BAND_BASE_I64);
    let heap = ctx
        .block()
        .icmp_ult(I64, &offset, HEAP_POINTER_BAND_SPAN_I64);
    branch(ctx, &heap, "arep.verify_header", &miss_l);
    let handle = ctx.block().and(I64, &bits, POINTER_MASK_I64);
    let word = emit_array_guard_word(ctx.block(), &handle);
    let ty = ctx.block().and(I32, &word, TYPE_MASK_I32);
    let array = crate::target_layout::emit_gc_type_is_array(ctx.block(), I32, &ty);
    branch(ctx, &array, "arep.verify_forwarding", &miss_l);
    let fwd_bit = ctx.block().and(I32, &word, FORWARDED_I32);
    let live = ctx.block().icmp_eq(I32, &fwd_bit, "0");
    // The read tests forwarding itself unless the storage is fixed.
    let moved_l = if r.unmoved() { &miss_l } else { &next_l };
    branch(ctx, &live, "arep.verify_descriptors", moved_l);
    let described =
        crate::expr::array_proto_guard::emit_array_element_descriptors(ctx.block(), &handle);
    let plain = ctx.block().xor(I1, &described, "true");
    branch(ctx, &plain, "arep.verify_extent", &miss_l);
    let ptr = ctx.block().inttoptr(I64, &handle);
    let length = ctx.block().load(I32, &ptr);
    let cap_ptr = ctx.block().gep(I8, &ptr, &[(I64, "4")]);
    let capacity = ctx.block().load(I32, &cap_ptr);
    if r.floor > 0 {
        // Invariant O: the read addresses slot 0 right behind the header.
        let first = ctx
            .block()
            .array_element_addr_with_capacity(&handle, &capacity, "0");
        let header = crate::target_layout::ARRAY_HEADER_SIZE_BYTES.to_string();
        let behind = ctx.block().add(I64, &handle, &header);
        let front = ctx.block().icmp_eq(I64, &first, &behind);
        branch(ctx, &front, "arep.verify_floor", &miss_l);
    }
    let floor = r.floor.to_string();
    let long = ctx.block().icmp_uge(I32, &length, &floor);
    let backed = ctx.block().icmp_uge(I32, &capacity, &floor);
    let extent = ctx.block().and(I1, &long, &backed);
    branch(ctx, &extent, "arep.verify_key", &miss_l);
    if read.in_floor {
        // The floor the key was proven below (a field read call's own).
        let below = ctx.block().icmp_ult(I32, idx, &read.key_floor.to_string());
        branch(ctx, &below, "arep.verify_stored", &miss_l);
    }
    if read.below_length {
        // The key was proven below this Array's own length (`walk_read`).
        let inside = ctx.block().icmp_ult(I32, idx, &length);
        branch(ctx, &inside, "arep.verify_walk", &miss_l);
    }
    if claimed {
        // A key at or past the length reads `undefined`.
        let inside = ctx.block().icmp_ult(I32, idx, &length);
        branch(ctx, &inside, "arep.verify_claimed", &miss_l);
    }
    if read.kept.is_some() {
        // The in-bounds read: the key is below this Array's length now.
        let inside = ctx.block().icmp_ult(I32, idx, &length);
        branch(ctx, &inside, "arep.verify_kept", &miss_l);
    }
    // The slot, when the store holds it. A claimed read's key names one.
    let stored = ctx.block().icmp_ult(I32, idx, &capacity);
    let unstored_l = if claimed { &miss_l } else { &next_l };
    branch(ctx, &stored, "arep.verify_slot", unstored_l);
    let addr = ctx
        .block()
        .array_element_addr_with_capacity(&handle, &capacity, idx);
    let slot = ctx.block().inttoptr(I64, &addr);
    let raw = ctx.block().load(I64, &slot);
    let hole = ctx.block().icmp_eq(I64, &raw, TAG_HOLE_I64);
    // A slot at or past the length is a hole; with `dense`, none below the
    // floor is.
    let past = ctx.block().icmp_uge(I32, idx, &length);
    let below = ctx.block().icmp_ult(I32, idx, &floor);
    let must_hole = past;
    // A dense Array of fixed length has no hole below its own length, which
    // such a key was just tested against.
    let no_hole = if claimed || read.kept == Some(true) || read.below_length && r.dense && r.fixed {
        "true".to_string()
    } else if r.dense {
        below
    } else {
        "false".to_string()
    };
    let present = ctx.block().xor(I1, &hole, "true");
    let stale = ctx.block().and(I1, &must_hole, &present);
    let gap = ctx.block().and(I1, &no_hole, &hole);
    let bad = ctx.block().or(I1, &stale, &gap);
    let good = ctx.block().xor(I1, &bad, "true");
    branch(ctx, &good, "arep.verify_present", &miss_l);
    branch(ctx, &present, "arep.verify_elem", &next_l);
    // A number-context read of a proven Number takes the slot as a double,
    // and a claimed read's slot holds a Number in any context.
    let elem = if (claimed || numeric && read.number) && r.elem == FactsElemRep::Boxed {
        FactsElemRep::F64
    } else {
        r.elem
    };
    elem_test(ctx, &raw, r, elem, &next_l, &miss_l);
    finish(ctx, miss, next, recv, r, &read.receiver.label());
}

/// The element kind test of a present slot `raw`: an I32 word for an
/// at-rest Array (`r.at_rest`, `expr::rest_elems`), else none for Boxed
/// (with `r.noptr`, R-NOPTR-ELEM: no pointer word, so a plain Number, an
/// INT32 box or a singleton special), a plain Number for F64, an int32
/// Number (never `-0`) for I32.
fn elem_test(
    ctx: &mut FnCtx<'_>,
    raw: &str,
    r: FactsArrRep,
    elem: FactsElemRep,
    next_l: &str,
    miss_l: &str,
) {
    if r.at_rest {
        crate::expr::rest_elems::witness_raw(ctx, raw, next_l, miss_l);
        return;
    }
    match elem {
        FactsElemRep::Boxed if r.noptr => {
            use crate::nanbox::INT32_TAG;
            let blk = ctx.block();
            let plain = crate::codegen::emit_plain_number_bits_test(blk, raw);
            let top16 = blk.lshr(I64, raw, "48");
            let special = blk.icmp_eq(I64, &top16, SPECIAL_TAG16_I64);
            let int32 = blk.icmp_eq(I64, &top16, &(INT32_TAG >> 48).to_string());
            let ok = blk.or(I1, &plain, &special);
            let ok = blk.or(I1, &ok, &int32);
            blk.cond_br(&ok, next_l, miss_l);
        }
        FactsElemRep::Boxed => ctx.block().br(next_l),
        FactsElemRep::F64 => {
            let plain = crate::codegen::emit_plain_number_bits_test(ctx.block(), raw);
            ctx.block().cond_br(&plain, next_l, miss_l);
        }
        FactsElemRep::I32 => {
            let plain = crate::codegen::emit_plain_number_bits_test(ctx.block(), raw);
            branch(ctx, &plain, "arr_rep.int32", miss_l);
            let x = ctx.block().bitcast_i64_to_double(raw);
            let ge = ctx.block().fcmp("oge", &x, "-2147483648.0");
            let le = ctx.block().fcmp("ole", &x, "2147483647.0");
            let in_range = ctx.block().and(I1, &ge, &le);
            branch(ctx, &in_range, "arr_rep.int32_exact", miss_l);
            let int = ctx.block().fptosi(DOUBLE, &x, I32);
            let back = ctx.block().sitofp(I32, &int, DOUBLE);
            let exact = ctx.block().fcmp("oeq", &back, &x);
            let not_negative_zero = ctx.block().icmp_ne(I64, raw, "-9223372036854775808");
            let mut ok = ctx.block().and(I1, &exact, &not_negative_zero);
            // −0 tolerance (wpfacts PR D): a tolerated element may be `-0`.
            if ctx.wpfacts.zero_tolerant_elems.get() {
                ok = ctx.block().or(I1, &ok, &exact);
            }
            ctx.block().cond_br(&ok, next_l, miss_l);
        }
    }
}

/// Check mode at an index store `target[key] = v` the facts took to be in
/// bounds (wpfacts `gen/in_bounds.rs`, `ElisionFacts::inbounds_stores`):
/// when `target` holds an Array and `key` is an index, the key is at most
/// the Array's length now, so the store leaves no hole. The facts prove it
/// only for a local `target` and a key that is a local or a local plus or
/// minus a literal: both are read again here, which evaluates nothing.
pub(in crate::expr) fn witness_in_bounds_store(
    ctx: &mut FnCtx<'_>,
    target: &Expr,
    key: &Expr,
    element_offset: u32,
) -> Result<()> {
    if !crate::verify_facts::enabled()
        || ctx.wpfacts_off
        || element_offset == 0
        || !ctx.wpfacts.inbounds_stores.contains(&element_offset)
    {
        return Ok(());
    }
    let literal = |e: &Expr| matches!(e, Expr::Integer(_) | Expr::Number(_));
    let pure_key = match key {
        Expr::LocalGet(_) => true,
        Expr::Binary { left, right, .. } => {
            matches!(left.as_ref(), Expr::LocalGet(_)) && literal(right)
        }
        _ => false,
    };
    if !matches!(target, Expr::LocalGet(_)) || !pure_key {
        return Ok(());
    }
    crate::verify_facts::covered(
        crate::verify_facts::Fact::ArrayRep,
        || serde_json::json!({ "store": "in bounds", "site": element_offset }),
    );
    let recv = crate::expr::lower_expr(ctx, target)?;
    let key = crate::expr::lower_expr(ctx, key)?;
    let miss = ctx.new_cold_block("inbounds.verify_miss");
    let next = ctx.new_block("inbounds.admitted");
    let (miss_l, next_l) = (ctx.block_label(miss), ctx.block_label(next));
    crate::verify_facts::tick(ctx);
    // Anything but a live ordinary Array: nothing is claimed.
    let bits = ctx.block().bitcast_double_to_i64(&recv);
    let offset = ctx.block().sub(I64, &bits, HEAP_POINTER_BAND_BASE_I64);
    let heap = ctx
        .block()
        .icmp_ult(I64, &offset, HEAP_POINTER_BAND_SPAN_I64);
    branch(ctx, &heap, "inbounds.header", &next_l);
    let handle = ctx.block().and(I64, &bits, POINTER_MASK_I64);
    let word = emit_array_guard_word(ctx.block(), &handle);
    let ty = ctx.block().and(I32, &word, TYPE_MASK_I32);
    let array = crate::target_layout::emit_gc_type_is_array(ctx.block(), I32, &ty);
    branch(ctx, &array, "inbounds.forwarding", &next_l);
    let fwd_bit = ctx.block().and(I32, &word, FORWARDED_I32);
    let live = ctx.block().icmp_eq(I32, &fwd_bit, "0");
    branch(ctx, &live, "inbounds.key", &next_l);
    // A key past the length that is an index (an integer below 2^32 - 1)
    // would leave a hole. Any other Number is a named property.
    let ptr = ctx.block().inttoptr(I64, &handle);
    let length = ctx.block().load(I32, &ptr);
    let length_f = ctx.block().uitofp(I32, &length, DOUBLE);
    let past = ctx.block().fcmp("ogt", &key, &length_f);
    branch(ctx, &past, "inbounds.index", &next_l);
    let small = ctx.block().fcmp("olt", &key, "4294967295.0");
    branch(ctx, &small, "inbounds.integral", &next_l);
    let idx = ctx.block().fptoui(DOUBLE, &key, I64);
    let back = ctx.block().uitofp(I64, &idx, DOUBLE);
    let whole = ctx.block().fcmp("oeq", &back, &key);
    let fine = ctx.block().xor(I1, &whole, "true");
    ctx.block().cond_br(&fine, &next_l, &miss_l);
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(
        ctx,
        "array rep: an index store in bounds (key at most the length)",
        crate::verify_facts::Fact::ArrayRep,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, &recv)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
    Ok(())
}

/// The miss block's report, then `next` is current.
fn finish(ctx: &mut FnCtx<'_>, miss: usize, next: usize, recv: &str, r: FactsArrRep, what: &str) {
    ctx.current_block = miss;
    let site = crate::verify_facts::site_arg(
        ctx,
        &format!(
            "array rep of {what}: elem {:?}, floor {}, dense {}, fixed {}, noptr {}",
            r.elem, r.floor, r.dense, r.fixed, r.noptr
        ),
        crate::verify_facts::Fact::ArrayRep,
        &[],
    );
    let _ = crate::verify_facts::check(
        ctx,
        I32,
        "perry_wpfacts_check_miss",
        &[(DOUBLE, recv)],
        &site,
    );
    ctx.block().unreachable();
    ctx.current_block = next;
}
