//! The rep-keyed element store: `a[k] = v` into a receiver the facts give
//! `FactsRep::Arr(r)` with Number elements (`r.elem` F64 or I32, not at
//! rest), through a key that is no proven index (the runtime-key store).
//!
//! Such a receiver holds only plain program Arrays (`index_get::
//! proven_array`, the read side of the same claim): each is a
//! `GC_TYPE_ARRAY` for its whole life with no element descriptor, never
//! frozen, sealed or made non-extensible (wpfacts makes such an Array hard,
//! and a hard Array has no rep), and every present slot holds a plain
//! double. So the store needs no band test, no type or integrity test and no
//! old-value classification:
//! - the forwarding test, unless the storage never moves (`r.unmoved()`);
//! - `idx <u capacity`, unless the facts bound the key to `[0, floor)`
//!   (`read.in_floor`): wpfacts `ArrRep` (C) gives every Array of the set
//!   `capacity >= floor` for its whole life, so such a key is always inside
//!   the storage;
//! - the slot is no hole: with the `[length, capacity)` hole invariant an
//!   own slot is below the length, and overwriting an own element asks
//!   nothing of the prototype chain. A key in `[0, floor)` of a `dense` rep
//!   needs no test: `ArrRep` (D) says no index below the floor is ever a
//!   hole, and (L) `length >= floor` makes it an own element. A hole at or
//!   below the length is an element add, stored inline under the default
//!   chain's index test (R-ELEM-ADD, `emit_add`);
//! - the value is a plain double: tested at run time unless it is widened
//!   from a native integer or the caller proves it (`value_plain`: native
//!   fp arithmetic, `type_analysis::expr_produces_canonical_raw_f64`, or a
//!   value the facts prove a Number, `facts_canonical::of`, never an INT32
//!   box). The element facts say a Number, but a Number's encoding may still
//!   be an INT32 box, so they alone do not prove the VALUE's word;
//! - the raw store, with no NaN select: a value that is a plain double
//!   (proven, or tested above) is outside the tag band, and the program's
//!   NaN invariant (`perry-runtime array::canonical_raw_f64`, #10779) keeps
//!   every NaN in circulation the hardware one (`0x7FF8_…`, or `0xFFF8_…`
//!   from `fneg` or the x86 default NaN): every raw-byte ingress (typed
//!   arrays, DataView, Buffer, wasm, FFI, structured clone) collapses a NaN
//!   payload, and arithmetic on such NaNs yields such NaNs. A slot then
//!   reads back as the same Number through any read; the raw stores of
//!   `expr_produces_canonical_raw_f64` values rest on the same invariant.
//! - No pointer is retired or stored: no barrier, no layout
//!   note, and the element kind (F64 or Any) admits a plain double.
//!
//! With every test proven (storage that never moves, a dense key below the
//! floor, a proven plain value) there is no miss and no miss arm.
//!
//! # The Boxed arm
//!
//! A rep with Boxed elements takes the store when its value carries
//! non-pointer bits by construction (`array_store_needs_write_barrier` is
//! false: `flags[k] = false`, `undefined`, `null`, a number). The receiver
//! claim is the same, so the forwarding, capacity and hole tests are the
//! same; two tests replace the value test:
//! - the Array is of element kind Any (`_reserved & 0x1080 == 0`): an F64
//!   Array takes a NaN-boxed word only through its kind transition, which the
//!   exact store makes;
//! - an overwritten own element is a singleton special (`undefined`, `null`,
//!   a boolean: top 16 bits 0x7FFC). Then no pointer is retired, and the
//!   value creates no edge: no barrier and no layout note, as for a Number.
//!   Any other old word takes the guarded inline store, which retires an
//!   old pointer inline (barrier and layout note).
//!
//! R-NOPTR-ELEM (`r.noptr`, wpfacts `ArrRep::noptr`): when no element word
//! of the rep's Arrays is ever a pointer (each is a double, an INT32 box, a
//! singleton special or the hole), the old own element retires no pointer
//! whatever it is: the special test goes, and with a dense key below the
//! floor the old slot is not loaded at all. The kind test stays (an F64-kind
//! Array takes a boolean only through its kind transition), and so does
//! every miss.
//!
//! A hole is the same element add (`emit_add`) under the kind test.
//!
//! A value that is a plain double (proven, as for Number elements: never an
//! INT32 box) needs less:
//! - R-PLAIN-KIND: no kind test. The raw double is a legal word of both
//!   element kinds; the kind test keeps only NaN-boxed words out of an F64
//!   Array. So `new Array(n)`, which is born F64 kind with every slot a
//!   hole, is filled with numbers here. The add tests the note bits itself.
//! - R-PLAIN-OLD: the old own element must only be no pointer (a double, an
//!   INT32 box, a short string or a special), not a singleton special. The
//!   hole is no pointer either, so the hole test comes first.
//!
//! Every miss (forwarded, out of the capacity, a hole past the length, an
//! index on the default chain, a growing store, a key at or past 2^31, a
//! boxed value) takes the caller's exact store, which
//! is the store the site had before (for the Boxed arm, the guarded inline
//! store in front of it). Each test is marked likely (`llvm.expect`).
//!
//! Check mode (`PERRY_VERIFY_FACTS=1`) tests the receiver's claim and the
//! slot the key names before the store (`array_rep::witness_read`); a miss
//! reports "array rep" and exits 86. `PERRY_FACTS_ARRAY_STORE=0` turns the
//! tier off (`PERRY_FACTS_ARRAY_TIER=0` does too).

use anyhow::Result;
use perry_hir::Expr;

use super::FnCtx;
use super::index_get::guarded_array::emit_array_guard_word;
use super::index_get::proven_array::{RepRead, rep_read};
use crate::codegen::FactsElemRep;
use crate::nanbox::{POINTER_MASK_I64, TAG_HOLE_I64};
use crate::types::{DOUBLE, I1, I8, I16, I32, I64};

/// `perry_abi::GC_FLAG_FORWARDED` in the header word's second byte.
const FORWARDED_I32: &str = "32768";
/// The header bits a layout note clears (`GC_LAYOUT_ALL_POINTERS | GC_ARRAY_ELEMENT_SHAPE`,
/// 0x2000 | 0x0800): an element add must find both clear, else the guarded store notes.
const ARRAY_NOTE_BITS_I16: &str = "10240"; // 0x2800
/// The raw-f64 element-kind bits in the Array's `_reserved` half-word
/// (`GC_ARRAY_RAW_F64_LAYOUT | GC_ARRAY_RAW_F64_HOLES`, 0x1080) and the note bits in
/// one mask (0x1080 | 0x2800), the Boxed arm's one test.
const ARRAY_KIND_AND_NOTE_BITS_I16: &str = "14464"; // 0x3880
/// The top 16 bits of the singleton specials (`TAG_UNDEFINED` .. `TAG_HOLE`).
const SPECIAL_TAG16_I64: &str = "32764"; // 0x7FFC

/// `PERRY_FACTS_ARRAY_STORE=0` (`off`, `false`) turns the tier off.
pub(crate) fn enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_FACTS_ARRAY_STORE"))
}

/// The receiver's rep for the element store `e` (`object[k] = v`), when the
/// tier takes it (module docs).
pub(crate) fn fact(ctx: &FnCtx<'_>, object: &Expr, e: &Expr) -> Option<RepRead> {
    if !enabled() || ctx.wpfacts_off {
        return None;
    }
    let Expr::IndexSet { element_offset, .. } = e else {
        return None;
    };
    let read = rep_read(ctx, object, *element_offset)?;
    // `in_floor`: the facts bound the store's key to `[0, floor)` at every
    // copy. The bound is the key signs' (`ElisionFacts::key_signs`, wpfacts
    // `element_keys::collect_signs`): the hull of the key node's integer
    // interval over every copy of every site at this offset, stores
    // included. `element_keys` hulls only the reads there, which may be
    // other expressions (`a[i][0] = v`: the read `a[i]` starts at the
    // same offset), so it never bounds a store's key.
    let in_floor = ctx
        .wpfacts
        .key_signs
        .get(element_offset)
        .is_some_and(|&(lo, hi)| lo >= 0 && hi < i64::from(read.rep.floor));
    let elem_ok = read.rep.elem != FactsElemRep::Boxed || boxed_store_admits(ctx, e);
    (!read.rep.at_rest && elem_ok).then_some(RepRead { in_floor, ..read })
}

/// The Boxed arm takes the store `e` when its value carries non-pointer bits
/// by construction (`array_store_needs_write_barrier` is false: a boolean,
/// `undefined`, `null`, a number): the store then creates no edge, and the
/// old slot is tested to retire none.
fn boxed_store_admits(ctx: &FnCtx<'_>, e: &Expr) -> bool {
    let Expr::IndexSet { value, .. } = e else {
        return false;
    };
    !super::helpers::array_store_needs_write_barrier(ctx, value)
}

/// `PERRY_STORE_ARM_DIAG=1`: one stderr line per rep-keyed store.
fn diag(ctx: &FnCtx<'_>, read: RepRead, tested: bool) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var("PERRY_STORE_ARM_DIAG").as_deref() == Ok("1")) {
        eprintln!(
            "[perry store arm] {} {} arm=rep elem={:?} floor={} moved={} value={} noptr={}",
            ctx.func.name,
            read.receiver.label(),
            read.rep.elem,
            read.rep.floor,
            !read.rep.unmoved() as u8,
            if tested { "tested" } else { "int" },
            read.rep.noptr as u8
        );
    }
}

/// The store of a plain double (`plain_value`) under `read` needs no test, so
/// it has no cold arm: `emit` writes the address and the raw store.
pub(super) fn is_test_free(read: RepRead, plain_value: bool) -> bool {
    let r = read.rep;
    r.elem != FactsElemRep::Boxed
        && r.unmoved()
        && read.in_floor
        && r.floor > 0
        && r.dense
        && plain_value
}

/// Store `val_double` at `arr_box[idx_i32]` under `read` (module docs).
/// `fallback` emits the site's exact store into the miss block.
pub(super) fn emit(
    ctx: &mut FnCtx<'_>,
    arr_box: &str,
    idx_i32: &str,
    val_double: &str,
    value_plain: bool,
    read: RepRead,
    fallback: impl FnOnce(&mut FnCtx<'_>) -> Result<String>,
) -> Result<String> {
    if ctx.block().is_terminated() {
        return Ok(val_double.to_owned());
    }
    let r = read.rep;
    crate::verify_facts::consumed(
        crate::verify_facts::Fact::ArrayRep,
        || serde_json::json!({ "receiver": read.receiver.label(), "floor": r.floor, "store": true }),
    );
    crate::facts_consumed::used();
    if crate::verify_facts::enabled() {
        super::index_get::array_rep::witness_read(ctx, arr_box, idx_i32, read, false, false);
    }
    // A value widened from a native i32 is a plain double, never NaN.
    let int_value = ctx
        .func
        .blocks()
        .iter()
        .rev()
        .any(|b| b.widened_i32_source(val_double).is_some());
    if value_plain && !int_value && crate::verify_facts::enabled() {
        super::facts_canonical::witness(
            ctx,
            val_double,
            super::facts_canonical::Num::Number,
            "array rep store value",
        )?;
    }
    let plain_value = int_value || value_plain;
    diag(ctx, read, !plain_value);
    let floor_key = read.in_floor && r.floor > 0;
    // The Boxed arm (module docs): a non-pointer value, tested slot unless
    // no element is ever a pointer (R-NOPTR-ELEM).
    let boxed = r.elem == FactsElemRep::Boxed;
    let old_tested = boxed && !r.noptr;
    if is_test_free(read, plain_value) {
        // No test is left: the store is the address and the raw store.
        super::store_census::bump(ctx, super::store_census::ELEM_STORE_INBOUNDS);
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(arr_box);
        let handle = blk.and(I64, &bits, POINTER_MASK_I64);
        let idx = blk.zext(I32, idx_i32, I64);
        let offset = blk.shl(I64, &idx, "3");
        let base = blk.add(
            I64,
            &handle,
            &crate::target_layout::ARRAY_HEADER_SIZE_BYTES.to_string(),
        );
        let addr = blk.add(I64, &base, &offset);
        let slot = blk.inttoptr(I64, &addr);
        // GC_STORE_AUDIT(POINTER_FREE): as below.
        blk.store(DOUBLE, val_double, &slot);
        return Ok(val_double.to_owned());
    }
    let cold_idx = ctx.new_cold_block("arep.set.cold");
    let merge_idx = ctx.new_block("arep.set.merge");
    let cold_label = ctx.block_label(cold_idx);
    let merge_label = ctx.block_label(merge_idx);
    // `cond` continues in a new block `name`; a miss takes the exact store.
    // A miss is unlikely: said here, since the miss block need not be a cold
    // helper call that `cold_paths` would weigh (the Boxed arm's miss is the
    // guarded store, whose fast arm avoids the call).
    let step = |ctx: &mut FnCtx<'_>, cond: &str, name: &str| {
        let on = ctx.new_block(name);
        let on_l = ctx.block_label(on);
        let cond = if crate::module::cold_paths_enabled() {
            ctx.block()
                .call(I1, "llvm.expect.i1", &[(I1, cond), (I1, "true")])
        } else {
            cond.to_string()
        };
        ctx.block().cond_br(&cond, &on_l, &cold_label);
        ctx.current_block = on;
    };
    let bits = ctx.block().bitcast_double_to_i64(arr_box);
    let handle = ctx.block().and(I64, &bits, POINTER_MASK_I64);
    if !r.unmoved() {
        // Growth moves the storage and forwards this header.
        let word = emit_array_guard_word(ctx.block(), &handle);
        let moved = ctx.block().and(I32, &word, FORWARDED_I32);
        let live = ctx.block().icmp_eq(I32, &moved, "0");
        match super::heal_holder::home(ctx, read.receiver) {
            Some(home) => {
                // R-HEAL-HOLDER: a forwarded holder takes the live head once;
                // this store is the exact store, every later one the live
                // path.
                let on = ctx.new_block("arep.set.live");
                let healing = ctx.new_cold_block("arep.set.heal");
                let (on_l, heal_l) = (ctx.block_label(on), ctx.block_label(healing));
                ctx.block().cond_br(&live, &on_l, &heal_l);
                ctx.current_block = healing;
                super::heal_holder::heal(ctx, &home, &handle)?;
                ctx.block().br(&cold_label);
                ctx.current_block = on;
            }
            None => step(ctx, &live, "arep.set.live"),
        }
    }
    // A key in `[0, floor)` is inside the storage (`ArrRep` C:
    // `capacity >= floor`); `floor > 0` then also fixes the element base.
    let capacity = if floor_key {
        None
    } else {
        let capacity = {
            let blk = ctx.block();
            let ptr = blk.inttoptr(I64, &handle);
            let cap_ptr = blk.gep(I8, &ptr, &[(I64, "4")]);
            blk.load(I32, &cap_ptr)
        };
        let inside = ctx.block().icmp_ult(I32, idx_i32, &capacity);
        step(ctx, &inside, "arep.set.inside");
        Some(capacity)
    };
    let addr = {
        let blk = ctx.block();
        if r.floor > 0 {
            // A defined length: the elements start behind the header.
            let idx = blk.zext(I32, idx_i32, I64);
            let offset = blk.shl(I64, &idx, "3");
            let base = blk.add(
                I64,
                &handle,
                &crate::target_layout::ARRAY_HEADER_SIZE_BYTES.to_string(),
            );
            blk.add(I64, &base, &offset)
        } else {
            let capacity = capacity.expect("a key outside the floor loads the capacity");
            blk.array_element_addr_with_capacity(&handle, &capacity, idx_i32)
        }
    };
    let slot = ctx.block().inttoptr(I64, &addr);
    let mut reserved_word: Option<String> = None;
    if plain_value {
        // A plain double is a legal word of either element kind, so the kind
        // is not tested (R-PLAIN-KIND). The add still tests the note bits
        // ([`emit_add`]).
    } else if boxed {
        // Element kind Any: an F64-kind Array takes no NaN-boxed word
        // without its kind transition, which the exact store makes. The same
        // load tests the note bits: a store into an Array that claims
        // all-pointer elements or a proven element shape takes the guarded
        // store, which notes the new element (an add must not skip the note).
        let blk = ctx.block();
        let reserved = super::index_set_guarded::emit_array_reserved(blk, &handle);
        let clear = blk.and(I16, &reserved, ARRAY_KIND_AND_NOTE_BITS_I16);
        let any_kind = blk.icmp_eq(I16, &clear, "0");
        reserved_word = Some(reserved);
        step(ctx, &any_kind, "arep.set.anykind");
    } else {
        let blk = ctx.block();
        let val_bits = blk.bitcast_double_to_i64(val_double);
        let plain = crate::codegen::emit_plain_number_bits_test(blk, &val_bits);
        step(ctx, &plain, "arep.set.plain");
    }
    // The slot holds an own element unless it is a hole: tested unless the
    // facts prove it (`ArrRep` D, L: a dense key below the floor). A hole is
    // an element add ([`emit_add`]).
    let tested_old = (!(floor_key && r.dense) || old_tested).then(|| ctx.block().load(I64, &slot));
    let mut add_end = None;
    if !(floor_key && r.dense) {
        let old = tested_old.clone().expect("a hole test loads the old slot");
        let hole = ctx.block().icmp_eq(I64, &old, TAG_HOLE_I64);
        let add_idx = ctx.new_block("arep.set.add");
        let store_idx = ctx.new_block("arep.set.store");
        let (add_l, store_l) = (ctx.block_label(add_idx), ctx.block_label(store_idx));
        ctx.block().cond_br(&hole, &add_l, &store_l);
        ctx.current_block = add_idx;
        emit_add(
            ctx,
            AddOperands {
                handle: &handle,
                idx_i32,
                val_double,
                slot: &slot,
            },
            floor_key,
            reserved_word.as_deref(),
            &cold_label,
            &merge_label,
        );
        add_end = Some(ctx.current_block_label());
        ctx.current_block = store_idx;
    }
    if old_tested && plain_value {
        // R-PLAIN-OLD: a plain double over a word that is no pointer retires
        // no edge and creates none. The test is the barrier's superset of
        // the layout note's pointer predicate: "maybe" for some tiny doubles,
        // never "no" for a pointer. A pointer takes the miss block, the
        // guarded store, whose barrier and layout note handle it; so does
        // every element a proven element shape covers (each is an object).
        let old = tested_old.expect("the Boxed arm loads the old slot");
        let blk = ctx.block();
        let pointer = super::write_barrier::emit_may_carry_heap_pointer_check(blk, &old);
        let scalar = blk.xor(I1, &pointer, "true");
        step(ctx, &scalar, "arep.set.scalar");
    } else if old_tested {
        // The Boxed arm retires no pointer: the old own element is one of
        // the singleton specials (`undefined`, `null`, a boolean; tag
        // 0x7FFC). Any other old word takes the miss block, the guarded
        // store, whose barrier and layout note handle a retired pointer.
        let old = tested_old.expect("the Boxed arm loads the old slot");
        let blk = ctx.block();
        let tag = blk.lshr(I64, &old, "48");
        let special = blk.icmp_eq(I64, &tag, SPECIAL_TAG16_I64);
        step(ctx, &special, "arep.set.special");
    }
    super::store_census::bump(ctx, super::store_census::ELEM_STORE_INBOUNDS);
    {
        let blk = ctx.block();
        let stored = val_double.to_string();
        // GC_STORE_AUDIT(POINTER_FREE): a plain double over an own Number
        // slot of an Array whose elements the facts prove Numbers, or (the
        // Boxed arm) a non-pointer word over a tested singleton special, or
        // a plain double over a tested non-pointer: no edge is created or
        // retired, so no barrier and no layout note; with
        // `noptr` no element word is a pointer, so none is retired.
        blk.store(DOUBLE, &stored, &slot);
        blk.br(&merge_label);
    }
    let fast_end = ctx.current_block_label();
    ctx.current_block = cold_idx;
    super::store_census::bump(ctx, super::store_census::ELEM_STORE_FALLBACK);
    let kept = fallback(ctx)?;
    let slow_end = ctx.current_block_label();
    ctx.block().br(&merge_label);
    ctx.current_block = merge_idx;
    if kept == val_double {
        return Ok(kept);
    }
    let mut incoming = vec![(val_double, fast_end.as_str()), (&kept, slow_end.as_str())];
    if let Some(label) = &add_end {
        incoming.push((val_double, label));
    }
    Ok(ctx.block().phi(DOUBLE, &incoming))
}

/// The lowered operands of an add.
#[derive(Clone, Copy)]
pub(crate) struct AddOperands<'a> {
    pub(crate) handle: &'a str,
    pub(crate) idx_i32: &'a str,
    pub(crate) val_double: &'a str,
    pub(crate) slot: &'a str,
}

/// R-ELEM-ADD: the store of a plain double into the hole `slot` at
/// `idx <u capacity`, a hole fill below the length or an append at it.
/// An absent own index makes [[Set]] walk the prototype chain
/// (OrdinarySet, ECMA-262 10.1.9.2); with no index on the default chain
/// (`emit_default_chain_index_clean`) the walk ends in CreateDataProperty on
/// the receiver. The receiver's own prototype needs no test: wpfacts makes
/// every Array that `Object.setPrototypeOf` or a `__proto__` write can
/// reach hard or metadata-written, and such an Array has no rep
/// (`arr_rep_beside`). Nor do extensibility or a non-writable `length`:
/// the rep's Arrays are never non-extensible and own no descriptor (module
/// docs). An append sets `length = idx + 1` (ArraySetLength); with
/// `floor_key` the key is below `floor <= length`, so a fill. The element
/// frontier rises as the runtime's `ek_note_slot` raises it. The add notes no
/// layout, so it requires `_reserved & 0x2800 == 0` (all-pointer claim and
/// element-shape proof both absent). Any other add
/// (past the length, an index on the default chain) takes `cold_label`.
fn emit_add(
    ctx: &mut FnCtx<'_>,
    AddOperands {
        handle,
        idx_i32,
        val_double,
        slot,
    }: AddOperands<'_>,
    floor_key: bool,
    reserved: Option<&str>,
    cold_label: &str,
    merge_label: &str,
) {
    // The add creates an element the layout note would record: an Array that
    // claims all-pointer elements (0x2000) or a proven element shape (0x0800)
    // takes the guarded store. The Boxed arm's kind test, when it has one,
    // tested both.
    if reserved.is_none() {
        let blk = ctx.block();
        let reserved = super::index_set_guarded::emit_array_reserved(blk, handle);
        let note = blk.and(I16, &reserved, ARRAY_NOTE_BITS_I16);
        let unclaimed = blk.icmp_eq(I16, &note, "0");
        let ok = ctx.new_block("arep.set.add.unnoted");
        let ok_l = ctx.block_label(ok);
        ctx.block().cond_br(&unclaimed, &ok_l, cold_label);
        ctx.current_block = ok;
    }
    let clean = super::array_proto_guard::emit_default_chain_index_clean(ctx.block());
    let length = if floor_key {
        None
    } else {
        let blk = ctx.block();
        let ptr = blk.inttoptr(I64, handle);
        Some(blk.load(I32, &ptr))
    };
    let admitted = match &length {
        Some(length) => {
            let blk = ctx.block();
            let within = blk.icmp_ule(I32, idx_i32, length);
            Some(blk.and(I1, &within, &clean))
        }
        None => (clean != "true").then_some(clean),
    };
    if let Some(admitted) = admitted {
        let ok = ctx.new_block("arep.set.add.ok");
        let ok_l = ctx.block_label(ok);
        ctx.block().cond_br(&admitted, &ok_l, cold_label);
        ctx.current_block = ok;
    }
    let fill = ctx.new_block("arep.set.add.fill");
    let fill_l = ctx.block_label(fill);
    if let Some(length) = length {
        let append = ctx.new_block("arep.set.append");
        let append_l = ctx.block_label(append);
        let at_length = ctx.block().icmp_eq(I32, idx_i32, &length);
        ctx.block().cond_br(&at_length, &append_l, &fill_l);
        ctx.current_block = append;
        super::store_census::bump(ctx, super::store_census::ELEM_STORE_APPEND);
        let blk = ctx.block();
        let next = blk.add(I32, idx_i32, "1");
        let ptr = blk.inttoptr(I64, handle);
        // GC_STORE_AUDIT(POINTER_FREE): the length word is an integer.
        blk.store(I32, &next, &ptr);
        blk.br(&fill_l);
    } else {
        ctx.block().br(&fill_l);
    }
    ctx.current_block = fill;
    super::store_census::bump(ctx, super::store_census::ELEM_STORE_INBOUNDS);
    let bits = {
        let blk = ctx.block();
        // GC_STORE_AUDIT(POINTER_FREE): a plain double (or, the Boxed arm,
        // another non-pointer word into an Array of kind Any) over a hole: no edge
        // is created or retired, so no barrier and no layout note.
        blk.store(DOUBLE, val_double, slot);
        blk.bitcast_double_to_i64(val_double)
    };
    ctx.note_ek_frontier(handle, idx_i32, &bits);
    ctx.block().br(merge_label);
}
