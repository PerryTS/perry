//! An inline, guarded, strictly-in-bounds element store for an array receiver
//! that is **not** a plain stack local.
//!
//! `lower_index_set_fast` (`expr/index.rs`) gives `a[i] = v` a full guarded
//! diamond, but only when `a` is a `LocalGet` with a slot — it needs the slot
//! to write a realloc'd head back to. Every other receiver shape —
//! `this.vals[i] = v`, `obj.arr[i] = v`, a closure-captured array — fell
//! straight through to a five-argument
//! `js_typed_feedback_array_set_f64_extend` call, **with no inline arm at
//! all**, while the matching READ (`index_get/guarded_array.rs`) has had a
//! complete inline diamond for both tiers all along.
//!
//! `gc-handoff/apps/pipeline.ts` is the shape that costs: `Registry.set`'s
//! `this.vals[i] = v` runs 1.44 M times, always onto an existing index.
//!
//! # What the guard proves, and why the fast arm is then sound
//!
//! | tested here | why |
//! |---|---|
//! | the box minus `POINTER_TAG << 48 \| 1 MiB` is below `2^47 - 1 MiB` | a heap pointer above the runtime-id band and below `is_valid_obj_ptr`'s 2^47 ceiling (#7396) |
//! | `([h-8] as i32) & 0x0407_80FF == GC_TYPE_ARRAY` | ONE header word: an ordinary array, not a growth stub, no element descriptors, not frozen / sealed / non-extensible (DESIGN arrayread §3) |
//! | `index <u capacity`, then an own slot, or a hole at or below length on a pristine prototype chain | an overwrite needs no prototype lookup; an add (a hole fill, or an append that also sets `length`) additionally proves that no inherited indexed property can intercept it |
//!
//! A forwarded stub fails the word; the cold arm follows one edge (no binding
//! to heal for `this.vals[i]`) and requires the destination's word. The
//! element kind is settled before the value is written
//! ([`emit_array_store_kind_value`]).
//!
//! An append (`index == length`) into a FULL array grows it through push's
//! `js_array_grow_for_push` and re-enters the live head with room
//! (R-APPEND-GROW, [`AppendGrow`]); a declined grow takes the exact store.
//!
//! # The number-over-number arm
//!
//! A store whose value is statically a Number (`value_is_numeric`) first
//! tests two words: the slot's old value and the new one are both plain
//! doubles ([`number_arm`]). Then nothing but the slot changes: no pointer
//! is retired or stored (no layout note, no barrier), a
//! plain double is right for either element kind once a NaN is the canonical
//! one, and the old value was no hole (no prototype question). The arm is
//! the NaN select, the raw store and the frontier row. Any other pair (a
//! hole fill, a pointer or an INT32 box on either side) takes the general
//! arm below, unchanged. `PERRY_NUMBER_STORE_ARM=0` emits no such arm.
//!
//! Both this path and `lower_index_set_fast`'s in-bounds arm settle the
//! element kind through the same [`emit_array_store_kind_value`], so the
//! F64 -> Any transition is one implementation.
//!
//! # The order of the general arm
//!
//! Kind note, write barrier, layout note, slot store, length. Every call comes
//! before the first write to the slot or the length, and the block that writes
//! holds no call. So the order does not depend on what the runtime's effects
//! table says about a note or a barrier.

use crate::expr::write_barrier::SlotUpkeep;
use anyhow::Result;

use crate::types::{DOUBLE, I1, I8, I16, I32, I64};

use super::index_get::guarded_array::{
    ARRAY_STORE_GUARD_EXPECT_I32, ARRAY_STORE_GUARD_MASK_I32, HEAP_POINTER_BAND_BASE_I64,
    emit_array_guard_word, heap_pointer_store_band_span_i64,
};
use super::write_barrier::{
    emit_layout_note_slot_aware_on_block, emit_layout_pointer_bearing_check,
};
use super::{
    FnCtx, emit_jsvalue_slot_store_on_block, emit_write_barrier_slot_value_and_generation_tested,
};

/// The canonical element index a DOUBLE key names, as an `i32`, or `-1` when
/// it names none (fractional, negative, non-finite, above `i32::MAX`, or any
/// NaN-boxed non-number such as a string or Symbol key). `-1` is exactly the
/// value [`emit_guarded_inbounds_array_store`]'s guard declines, so a caller
/// can hand every key to it and keep ONE slow arm for the rejected ones.
///
/// Both numeric encodings are recognised: a plain double and an
/// `INT32_TAG`-boxed integer (a loop counter that was boxed on the way in).
/// The conversion never feeds `fptosi` an out-of-range or NaN input, which
/// would be poison.
///
/// N10: the guard's one bound is `idx <u capacity`, so a widened native
/// index enters as it is: a negative one is at least 2^31 unsigned and
/// declines onto the same arm as `-1` (`index_key::normalize_unsigned`).
pub(super) fn emit_canonical_element_index_i32(ctx: &mut FnCtx<'_>, idx_double: &str) -> String {
    super::index_key::normalize_unsigned(ctx, idx_double, None)
}

/// The raw-f64 element-kind bits in `_reserved`: `GC_ARRAY_RAW_F64_LAYOUT`
/// (0x80, dense) | `GC_ARRAY_RAW_F64_HOLES` (0x1000). Either one makes every
/// non-hole slot a Number stored as its canonical double.
const ARRAY_F64_KIND_BITS_I16: &str = "4224"; // 0x1080
/// `0x7FF8_0000_0000_0000`, the one NaN an F64 slot may hold.
const CANONICAL_NAN_I64: &str = "9221120237041090560";

/// The array's `_reserved` half-word (its own flags), loaded from `handle`.
pub(super) fn emit_array_reserved(blk: &mut crate::block::LlBlock, handle: &str) -> String {
    let reserved_addr = blk.sub(I64, handle, "6");
    let reserved_ptr = blk.inttoptr(I64, &reserved_addr);
    blk.load(I16, &reserved_ptr)
}

/// The value an element store into the live array `arr_handle` must write,
/// with the array's element kind settled first (DESIGN arrayread §3):
///
/// * kind Any (both F64 bits clear): `val_double` unchanged. This is the hot
///   test, `reserved & 0x1080` and one branch.
/// * kind F64, `val_double` a plain double: the double with any NaN collapsed
///   to the canonical one (a select, no call).
/// * kind F64, anything NaN-boxed: the cold arm, ONE call,
///   `js_array_note_numeric_write_value`. Its note
///   runs BEFORE the store, so a non-Number clears the F64 bits before its
///   bits land in a slot a raw-f64 reader trusts; a Number (an `INT32` box)
///   keeps the kind and is written as its double.
///
/// Emits into the current block and leaves a fresh join block current.
pub(super) fn emit_array_store_kind_value(
    ctx: &mut FnCtx<'_>,
    arr_handle: &str,
    val_double: &str,
    block_prefix: &str,
) -> String {
    let f64_idx = ctx.new_block(&format!("{}.kind.f64", block_prefix));
    let canon_idx = ctx.new_block(&format!("{}.kind.canon", block_prefix));
    let cold_idx = ctx.new_cold_block(&format!("{}.kind.cold", block_prefix));
    let done_idx = ctx.new_block(&format!("{}.kind.done", block_prefix));
    let f64_label = ctx.block_label(f64_idx);
    let canon_label = ctx.block_label(canon_idx);
    let cold_label = ctx.block_label(cold_idx);
    let done_label = ctx.block_label(done_idx);
    let entry_end = {
        let blk = ctx.block();
        let reserved = emit_array_reserved(blk, arr_handle);
        let kind_bits = blk.and(I16, &reserved, ARRAY_F64_KIND_BITS_I16);
        let is_f64 = blk.icmp_ne(I16, &kind_bits, "0");
        blk.cond_br(&is_f64, &f64_label, &done_label);
        blk.label.clone()
    };
    ctx.current_block = f64_idx;
    {
        let blk = ctx.block();
        let bits = blk.bitcast_double_to_i64(val_double);
        // NaN-boxed iff the sign-cleared word reaches the tag band: the
        // positive tags 0x7FF9..=0x7FFF and HANDLE_TAG's mirror 0xFFF9.
        // Numeric ingress canonicalizes every other NaN payload.
        let magnitude = blk.and(I64, &bits, "9223372036854775807");
        let is_boxed = blk.icmp_uge(
            I64,
            &magnitude,
            &crate::nanbox::i64_literal(crate::nanbox::SHORT_STRING_TAG),
        );
        blk.cond_br(&is_boxed, &cold_label, &canon_label);
    }
    ctx.current_block = canon_idx;
    let canonical = {
        let blk = ctx.block();
        let is_nan = blk.fcmp("uno", val_double, val_double);
        let nan = blk.bitcast_i64_to_double(CANONICAL_NAN_I64);
        let v = blk.select(I1, &is_nan, DOUBLE, &nan, val_double);
        blk.br(&done_label);
        v
    };
    ctx.current_block = cold_idx;
    super::store_census::bump(ctx, super::store_census::ELEM_STORE_F64_COLD);
    let cold_value = {
        // The note (the header write comes first: it clears both F64 bits
        // unless the value is a Number), the kind re-read and the conversion,
        // in one runtime call.
        let blk = ctx.block();
        let v = blk.call(
            DOUBLE,
            "js_array_note_numeric_write_value",
            &[(I64, arr_handle), (DOUBLE, val_double)],
        );
        blk.br(&done_label);
        v
    };
    ctx.current_block = done_idx;
    let canon_end = ctx.block_label(canon_idx);
    let cold_end = ctx.block_label(cold_idx);
    ctx.block().phi(
        DOUBLE,
        &[
            (val_double, &entry_end),
            (&canonical, &canon_end),
            (&cold_value, &cold_end),
        ],
    )
}

/// `PERRY_NUMBER_STORE_ARM=0` (`off`, `false`): no guarded store has the
/// number-over-number arm (module docs).
pub(crate) fn number_arm_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| perry_hir::fact_flags::switch_on("PERRY_NUMBER_STORE_ARM"))
}

/// `PERRY_STORE_ARM_DIAG=1`: one stderr line per guarded store that gets the
/// number-over-number arm, with whether its value needs the run-time test.
fn number_arm_diag(ctx: &FnCtx<'_>, block_prefix: &str, tested: bool) {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    if *ON.get_or_init(|| std::env::var("PERRY_STORE_ARM_DIAG").as_deref() == Ok("1")) {
        eprintln!(
            "[perry store arm] {} {} arm=number value={}",
            ctx.func.name,
            block_prefix,
            if tested { "tested" } else { "int" }
        );
    }
}

/// The lowered operands of a number store.
#[derive(Clone, Copy)]
pub(crate) struct NumberStore<'a> {
    pub(crate) arr_handle: &'a str,
    pub(crate) element_addr: &'a str,
    pub(crate) idx_i32: &'a str,
    pub(crate) old_bits: &'a str,
    pub(crate) val_double: &'a str,
}

/// The number-over-number arm of a guarded store (module docs), emitted in
/// the block that holds the admitted slot: `old_bits` is the word the probe
/// loaded from `element_addr`, a slot of the live array `arr_handle` below
/// its capacity. A pair of plain doubles is stored here and leaves for
/// `merge_label`; the block that is current on return holds every other
/// pair, with nothing written.
fn number_arm(
    ctx: &mut FnCtx<'_>,
    NumberStore {
        arr_handle,
        element_addr,
        idx_i32,
        old_bits,
        val_double,
    }: NumberStore<'_>,
    block_prefix: &str,
    merge_label: &str,
) -> String {
    // A value widened from a native i32 is a plain double, never NaN.
    let int_value = ctx
        .func
        .blocks()
        .iter()
        .rev()
        .any(|b| b.widened_i32_source(val_double).is_some());
    number_arm_diag(ctx, block_prefix, !int_value);
    let num_idx = ctx.new_block(&format!("{}.num", block_prefix));
    let general_idx = ctx.new_block(&format!("{}.general", block_prefix));
    let num_label = ctx.block_label(num_idx);
    let general_label = ctx.block_label(general_idx);
    {
        let blk = ctx.block();
        let mut both = crate::codegen::emit_plain_number_bits_test(blk, old_bits);
        if !int_value {
            let val_bits = blk.bitcast_double_to_i64(val_double);
            let new_plain = crate::codegen::emit_plain_number_bits_test(blk, &val_bits);
            both = blk.and(I1, &both, &new_plain);
        }
        blk.cond_br(&both, &num_label, &general_label);
    }
    ctx.current_block = num_idx;
    super::store_census::bump(ctx, super::store_census::ELEM_STORE_INBOUNDS);
    let value_bits = {
        let blk = ctx.block();
        let stored = if int_value {
            val_double.to_string()
        } else {
            // An F64 slot holds one NaN, the canonical one.
            let is_nan = blk.fcmp("uno", val_double, val_double);
            let nan = blk.bitcast_i64_to_double(CANONICAL_NAN_I64);
            blk.select(I1, &is_nan, DOUBLE, &nan, val_double)
        };
        let element_ptr = blk.inttoptr(I64, element_addr);
        // GC_STORE_AUDIT(POINTER_FREE): a plain double over a plain double
        // (both tested above): no edge is created or retired, so no barrier
        // and no layout note; the element kind admits it either way.
        blk.store(DOUBLE, &stored, &element_ptr);
        blk.bitcast_double_to_i64(&stored)
    };
    ctx.note_ek_frontier(arr_handle, idx_i32, &value_bits);
    // The frontier update can split the number arm before the join.
    let number_end = ctx.current_block_label();
    ctx.block().br(merge_label);
    ctx.current_block = general_idx;
    number_end
}

/// What the store has to keep up to date.
#[derive(Clone, Copy)]
pub(crate) struct InboundsStoreMode {
    pub(crate) layout_note_needed: bool,
    pub(crate) write_barrier_needed: bool,
    pub(crate) value_is_numeric: bool,
    pub(crate) append_grow: AppendGrow,
}

/// Emit the guarded diamond. `fallback` emits the original slow arm (the
/// runtime call plus whatever bookkeeping it owns) into the block that is
/// current when it runs.
///
/// `idx_i32` must already be materialized in the *entry* block — it is used by
/// the guard and by the fast arm, and both dominate.
pub(super) fn emit_guarded_inbounds_array_store(
    ctx: &mut FnCtx<'_>,
    arr_box: &str,
    idx_i32: &str,
    val_double: &str,
    block_prefix: &str,
    InboundsStoreMode {
        layout_note_needed,
        write_barrier_needed,
        value_is_numeric,
        append_grow,
    }: InboundsStoreMode,
    fallback: impl FnOnce(&mut FnCtx<'_>) -> Result<String>,
) -> Result<String> {
    emit_guarded_inbounds_array_store_keyed(
        ctx,
        arr_box,
        StoreIndex::I32(idx_i32),
        val_double,
        block_prefix,
        InboundsStoreMode {
            layout_note_needed,
            write_barrier_needed,
            value_is_numeric,
            append_grow,
        },
        fallback,
    )
}

/// R-APPEND-GROW: what the guarded tier does with an append
/// (`idx == length`) that finds the array full.
///
/// The append is admitted by everything push's inline grow requires (the
/// guard word: an ordinary non-forwarded array, no element descriptors, not
/// frozen / sealed / non-extensible, a null named layout so `length` is
/// writable; then the default prototype chain), so it asks
/// `js_array_grow_for_push` for room, exactly as a full push does. The helper
/// never collects, runs JavaScript or throws; it declines (null) anything
/// else (an old or large source, `length >= 1e8`), which takes the exact
/// store unchanged. A grown head re-enters `<prefix>.deref.live`, so the
/// store itself is the unchanged in-capacity append.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum AppendGrow {
    /// No inline grow: a full array takes the exact store (a receiver that
    /// may not be an Array at all, or `PERRY_PUSH_GROW_INLINE=0`).
    Off,
    /// Grow, and leave the forwarding stub for the receiver's holder (a
    /// property, a capture): the exact store has no binding to heal either.
    Forwarded,
    /// Grow, and write the grown head back to local `id` through the exact
    /// store's chain (`index_set_head::emit_local_head_writeback`).
    Local(u32),
    /// [`Self::Local`] where the operands may have assigned the local since
    /// the receiver was read (`index_set_head::may_assign`): the head goes back
    /// only while the local still holds the receiver.
    LocalIfHeld(u32),
}

impl AppendGrow {
    /// The grow for a receiver expression: its binding when it is a local.
    pub(super) fn for_receiver(object: &perry_hir::Expr, may_assign: bool) -> Self {
        if !super::array_push::grow_for_push_enabled() {
            return Self::Off;
        }
        match object {
            perry_hir::Expr::LocalGet(id) if may_assign => Self::LocalIfHeld(*id),
            perry_hir::Expr::LocalGet(id) => Self::Local(*id),
            _ => Self::Forwarded,
        }
    }

    /// [`Self::Forwarded`] unless `PERRY_PUSH_GROW_INLINE=0`.
    pub(super) fn forwarded() -> Self {
        if super::array_push::grow_for_push_enabled() {
            Self::Forwarded
        } else {
            Self::Off
        }
    }
}

/// The key of a guarded store: an already-materialized `i32`, or a DOUBLE key
/// whose canonical element index ([`emit_canonical_element_index_i32`]) is
/// computed only once the receiver has branded as an Array, so a declining
/// receiver (the untyped route's typed arrays and Buffers) never pays for it.
#[derive(Clone, Copy)]
pub(super) enum StoreIndex<'a> {
    I32(&'a str),
    CanonicalOfDouble(&'a str),
}

/// [`emit_guarded_inbounds_array_store`] with a [`StoreIndex`] key.
pub(super) fn emit_guarded_inbounds_array_store_keyed(
    ctx: &mut FnCtx<'_>,
    arr_box: &str,
    index: StoreIndex<'_>,
    val_double: &str,
    block_prefix: &str,
    InboundsStoreMode {
        layout_note_needed,
        write_barrier_needed,
        value_is_numeric,
        append_grow,
    }: InboundsStoreMode,
    fallback: impl FnOnce(&mut FnCtx<'_>) -> Result<String>,
) -> Result<String> {
    // An operand may have emitted a throw + unreachable. LlBlock drops
    // instructions after a terminator; opening the store diamond would then
    // reference those dropped values from fresh blocks (#11450). Match the
    // local-array fast path and leave the terminated path untouched.
    if ctx.block().is_terminated() {
        return Ok(val_double.to_owned());
    }

    let deref_idx = ctx.new_block(&format!("{}.deref", block_prefix));
    let fast_idx = ctx.new_block(&format!("{}.fast", block_prefix));
    let slow_idx = ctx.new_cold_block(&format!("{}.slow", block_prefix));
    let merge_idx = ctx.new_block(&format!("{}.merge", block_prefix));
    let deref_label = ctx.block_label(deref_idx);
    let fast_label = ctx.block_label(fast_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);

    let probe_idx = ctx.new_block(&format!("{}.probe", block_prefix));
    let probe_label = ctx.block_label(probe_idx);
    // ONE header word is the structural guard (DESIGN arrayread §3): the
    // read's mask plus the integrity bits. The receiver is a heap pointer iff
    // its box, less `POINTER_TAG << 48 | 1 MiB`, lands in the band below
    // the target's `is_valid_obj_ptr` ceiling (#7396); the handle is then that offset plus the floor.
    let band_offset = {
        let store_span = heap_pointer_store_band_span_i64(ctx.target_triple);
        let blk = ctx.block();
        let arr_bits = blk.bitcast_double_to_i64(arr_box);
        let band_offset = blk.sub(I64, &arr_bits, HEAP_POINTER_BAND_BASE_I64);
        let in_band = blk.icmp_ult(I64, &band_offset, &store_span);
        blk.cond_br(&in_band, &deref_label, &slow_label);
        band_offset
    };

    ctx.current_block = deref_idx;
    let follow_idx = ctx.new_block(&format!("{}.deref.follow", block_prefix));
    let follow_label = ctx.block_label(follow_idx);
    let follow_check_idx = ctx.new_block(&format!("{}.deref.follow.check", block_prefix));
    let follow_check_label = ctx.block_label(follow_check_idx);
    let live_deref_idx = ctx.new_block(&format!("{}.deref.live", block_prefix));
    let live_deref_label = ctx.block_label(live_deref_idx);
    let (arr_handle, deref_end) = {
        let blk = ctx.block();
        let arr_handle = blk.add(
            I64,
            &band_offset,
            crate::expr::receiver_range::HANDLE_FLOOR_LITERAL,
        );
        let word = emit_array_guard_word(blk, &arr_handle);
        let masked = blk.and(I32, &word, ARRAY_STORE_GUARD_MASK_I32);
        let word_ok = blk.icmp_eq(I32, &masked, ARRAY_STORE_GUARD_EXPECT_I32);
        let word_ok =
            super::index_get::guarded_array::emit_and_no_named_layout(blk, &word_ok, &arr_handle);
        blk.cond_br(&word_ok, &live_deref_label, &follow_label);
        (arr_handle, blk.label.clone())
    };

    // Cold: a growth/evacuation stub. `this.vals[i] = v` has no binding to
    // heal, so the stub is followed one edge here, off the hot path, and the
    // destination must pass the same word. A receiver that is not an Array
    // (the untyped route's typed arrays and Buffers) leaves on its type byte.
    ctx.current_block = follow_idx;
    let forwarding_target = {
        let blk = ctx.block();
        let gc_type_ptr = {
            let addr = blk.sub(I64, &arr_handle, "8");
            blk.inttoptr(I64, &addr)
        };
        let gc_type = blk.load(I8, &gc_type_ptr);
        let is_array = crate::target_layout::emit_gc_type_is_array(blk, I8, &gc_type);
        let gc_flags_ptr = {
            let addr = blk.sub(I64, &arr_handle, "7");
            blk.inttoptr(I64, &addr)
        };
        let gc_flags = blk.load(I8, &gc_flags_ptr);
        let forwarded_bits = blk.and(I8, &gc_flags, "128");
        let is_forwarded = blk.icmp_ne(I8, &forwarded_bits, "0");
        let is_stub = blk.and(I1, &is_array, &is_forwarded);
        let target_idx = ctx.new_block(&format!("{}.deref.follow.target", block_prefix));
        let target_label = ctx.block_label(target_idx);
        ctx.block().cond_br(&is_stub, &target_label, &slow_label);
        ctx.current_block = target_idx;
        let blk = ctx.block();
        let original_arr_ptr = blk.inttoptr(I64, &arr_handle);
        let target = blk.load(I64, &original_arr_ptr);
        // A forwarding word is not trusted until its address is in the heap
        // band: never read the destination header speculatively.
        let target_top = blk.lshr(I64, &target, "48");
        let target_top_clear = blk.icmp_eq(I64, &target_top, "0");
        let target_above_band = blk.icmp_ugt(
            I64,
            &target,
            crate::expr::receiver_range::HANDLE_BAND_TOP_LITERAL,
        );
        let target_ok = blk.and(I1, &target_top_clear, &target_above_band);
        blk.cond_br(&target_ok, &follow_check_label, &slow_label);
        target
    };
    ctx.current_block = follow_check_idx;
    {
        let blk = ctx.block();
        let word = emit_array_guard_word(blk, &forwarding_target);
        let masked = blk.and(I32, &word, ARRAY_STORE_GUARD_MASK_I32);
        let word_ok = blk.icmp_eq(I32, &masked, ARRAY_STORE_GUARD_EXPECT_I32);
        let word_ok = super::index_get::guarded_array::emit_and_no_named_layout(
            blk,
            &word_ok,
            &forwarding_target,
        );
        blk.cond_br(&word_ok, &live_deref_label, &slow_label);
    }

    ctx.current_block = live_deref_idx;
    let live_handle = {
        let follow_end = ctx.block_label(follow_check_idx);
        ctx.block().phi(
            I64,
            &[(&arr_handle, &deref_end), (&forwarding_target, &follow_end)],
        )
    };
    let idx_i32 = match index {
        StoreIndex::I32(idx) => idx.to_string(),
        StoreIndex::CanonicalOfDouble(idx_double) => {
            emit_canonical_element_index_i32(ctx, idx_double)
        }
    };
    let idx_i32 = idx_i32.as_str();
    let grow_idx =
        (append_grow != AppendGrow::Off).then(|| ctx.new_block(&format!("{}.grow", block_prefix)));
    {
        // `idx <u capacity` (a negative index wraps high). With the
        // `[length, capacity)` hole invariant (`array_truncate_length`), a
        // non-hole slot below capacity is below `length`, so the probe below
        // is the whole bounds test.
        let full_label = grow_idx
            .map(|idx| ctx.block_label(idx))
            .unwrap_or_else(|| slow_label.clone());
        let blk = ctx.block();
        let arr_ptr = blk.inttoptr(I64, &live_handle);
        let capacity_ptr = blk.gep(I8, &arr_ptr, &[(I64, "4")]);
        let capacity = blk.load(I32, &capacity_ptr);
        let within_capacity = blk.icmp_ult(I32, idx_i32, &capacity);
        blk.cond_br(&within_capacity, &probe_label, &full_label);
    }
    if let Some(grow_idx) = grow_idx {
        // R-APPEND-GROW ([`AppendGrow`]): `idx >=u capacity >= length`, so
        // `idx == length` is an append into a full array. The guard word was
        // proved on `live_handle`; the add's prototype test is the hole
        // arm's own. Anything else (a key past the length, a declined grow)
        // is the exact store, as before.
        ctx.current_block = grow_idx;
        let call_idx = ctx.new_block(&format!("{}.grow.call", block_prefix));
        let grown_idx = ctx.new_block(&format!("{}.grown", block_prefix));
        let (call_label, grown_label) = (ctx.block_label(call_idx), ctx.block_label(grown_idx));
        {
            let blk = ctx.block();
            let arr_ptr = blk.inttoptr(I64, &live_handle);
            let length = blk.load(I32, &arr_ptr);
            let at_length = blk.icmp_eq(I32, idx_i32, &length);
            let reserved = emit_array_reserved(blk, &live_handle);
            let default_chain =
                super::array_proto_guard::emit_array_default_prototype_chain(blk, &reserved);
            let can_grow = blk.and(I1, &at_length, &default_chain);
            blk.cond_br(&can_grow, &call_label, &slow_label);
        }
        ctx.current_block = call_idx;
        let unchanged = match append_grow {
            AppendGrow::LocalIfHeld(id) => {
                Some(super::index_set_head::still_holds(ctx, id, arr_box)?)
            }
            _ => None,
        };
        let grown = {
            let blk = ctx.block();
            let grown = blk.call(
                I64,
                super::array_push::GROW_FOR_PUSH,
                &[(I64, &live_handle)],
            );
            let declined = blk.icmp_eq(I64, &grown, "0");
            blk.cond_br(&declined, &slow_label, &grown_label);
            grown
        };
        ctx.current_block = grown_idx;
        if let AppendGrow::Local(id) | AppendGrow::LocalIfHeld(id) = append_grow {
            super::index_set_head::emit_local_head_writeback(
                ctx,
                id,
                unchanged.as_deref(),
                &grown,
            )?;
        }
        // The grown head has room, the copied `_reserved` facts and holes in
        // `[length, capacity)`: the in-capacity append below stores into it.
        ctx.block().br(&live_deref_label);
        let grown_end = ctx.block_label(ctx.current_block);
        let patched = ctx
            .func
            .block_mut(live_deref_idx)
            .expect("deref.live exists")
            .add_phi_incoming(&live_handle, &grown, &grown_end);
        assert!(patched, "deref.live opens with the head phi");
    }

    // The slot must hold a value: an own data property, so the store is a
    // plain overwrite that never consults the prototype chain. A hole is an
    // add: admit only a hole at or below length whose prototype chain is
    // proven free of indexed properties.
    ctx.current_block = probe_idx;
    let (element_addr, old_bits) = {
        let blk = ctx.block();
        let idx_i64 = blk.zext(I32, idx_i32, I64);
        let byte_offset = blk.shl(I64, &idx_i64, "3");
        let elements_addr = blk.array_elements_addr(&live_handle);
        let element_addr = blk.add(I64, &elements_addr, &byte_offset);
        let element_ptr = blk.inttoptr(I64, &element_addr);
        let old = blk.load(I64, &element_ptr);
        let is_hole = blk.icmp_eq(I64, &old, crate::nanbox::TAG_HOLE_I64);
        let hole_idx = ctx.new_block(&format!("{}.hole", block_prefix));
        let hole_label = ctx.block_label(hole_idx);
        ctx.block().cond_br(&is_hole, &hole_label, &fast_label);
        ctx.current_block = hole_idx;
        // R-ELEM-ADD: a hole below length, or the slot at length, is an
        // element add. Unlike an own-slot overwrite it must prove the
        // prototype cannot intercept; the guard word already proved the
        // array extensible with no named layout, so its `length` is
        // writable. An append (`idx == length`) publishes `length = idx + 1`
        // after the store, at the end of the general arm (a hole is never a
        // plain number, so an add never takes the number arm). A full array
        // grows first (`<prefix>.grow`, [`AppendGrow`]) and comes back here
        // with room.
        let blk = ctx.block();
        let arr_ptr = blk.inttoptr(I64, &live_handle);
        let length = blk.load(I32, &arr_ptr);
        let within_length = blk.icmp_ule(I32, idx_i32, &length);
        let reserved = emit_array_reserved(blk, &live_handle);
        let default_chain =
            super::array_proto_guard::emit_array_default_prototype_chain(blk, &reserved);
        let can_add = blk.and(I1, &within_length, &default_chain);
        ctx.block().cond_br(&can_add, &fast_label, &slow_label);
        (element_addr, old)
    };

    ctx.current_block = fast_idx;
    let number_end = if value_is_numeric && number_arm_enabled() {
        Some(number_arm(
            ctx,
            NumberStore {
                arr_handle: &live_handle,
                element_addr: &element_addr,
                idx_i32,
                old_bits: &old_bits,
                val_double,
            },
            block_prefix,
            &merge_label,
        ))
    } else {
        None
    };
    super::store_census::bump(ctx, super::store_census::ELEM_STORE_INBOUNDS);
    // #7715 B3: the barrier is emitted separately, behind an inline live test
    // of the stored VALUE and then of the parent array's generation, so the
    // store emitter is told not to emit it. It lands between the kind note and
    // the layout note.
    //
    // The layout note deliberately stays OUTSIDE the value test even though
    // the class-field emitter puts its own note inside one: `layout_note_slot`
    // funnels `crate::array::note_element_store` (#7480), and a non-pointer
    // stored over a pointer is exactly the store that must clear
    // `GC_ARRAY_ELEMENT_SHAPE`. Class fields have no such per-slot array
    // invariant, which is why that half of #7511's argument does not transfer.
    // The kind is settled BEFORE the value is written: an F64 array takes a
    // Number as its canonical double, and anything else clears the F64 bits
    // first (`emit_array_store_kind_value`).
    let stored_value = emit_array_store_kind_value(ctx, &live_handle, val_double, block_prefix);
    let stored = stored_value.as_str();
    // GCCONC slice 3: the barrier runs BEFORE the store so the SATB log reads
    // the word the store drops. `live_handle` is the live head `deref.live`
    // just proved through its own `obj_type == GC_TYPE_ARRAY` /
    // `!GC_FLAG_FORWARDED` header reads, so it is a live, non-forwarded GC
    // array user pointer, the precondition for reading its header byte. A
    // value with non-pointer bits by construction still drops the old word:
    // the numeric-only arm.
    {
        let bits = ctx.block().bitcast_double_to_i64(stored);
        if write_barrier_needed {
            emit_write_barrier_slot_value_and_generation_tested(
                ctx,
                &live_handle,
                &live_handle,
                &element_addr,
                &bits,
                block_prefix,
                super::write_barrier::SlotStore::Overwrite,
            );
        } else {
            super::write_barrier::emit_satb_numeric_overwrite_barrier(
                ctx,
                &live_handle,
                &element_addr,
                &bits,
                &format!("{block_prefix}.num"),
            );
        }
    }
    // The live (possibly forwarded-once) head proved by `deref.live`. The slot's
    // word is read again: the calls above stand between it and the probe.
    let arr_handle = live_handle;
    let (element_ptr, value_bits, old_bits) = {
        let blk = ctx.block();
        let element_ptr = blk.inttoptr(I64, &element_addr);
        let value_bits = blk.bitcast_double_to_i64(stored);
        let old_bits = if layout_note_needed {
            blk.load(I64, &element_ptr)
        } else {
            old_bits
        };
        (element_ptr, value_bits, old_bits)
    };
    if layout_note_needed {
        // The scalar-aware note itself, opened up: the runtime
        // (`layout_note_slot_aware`) returns without acting when the old
        // and new values share a pointer classification — unless both are
        // pointers AND the array carries an element-shape proof
        // (`GC_ARRAY_ELEMENT_SHAPE` in the `_reserved` word `deref.live`
        // already loaded), which the pointer-over-pointer arm maintains. A
        // classification change must always reach `layout_note_slot`.
        // Decide that inline with the exact runtime predicate and call the
        // note only when it has work: the ECS `ents[id] = arch` store is a
        // pointer over a pointer into a proof-free array on every iteration.
        let note_needed = {
            let reserved = emit_array_reserved(ctx.block(), &arr_handle);
            let blk = ctx.block();
            // `write_barrier_needed == false` is the caller's proof that the
            // value carries non-pointer bits by construction
            // (`array_store_needs_write_barrier`), so its classification is a
            // constant and only the RETIRED value's needs testing.
            let new_is_pointer = if write_barrier_needed {
                emit_layout_pointer_bearing_check(blk, &value_bits)
            } else {
                "false".to_string()
            };
            let old_is_pointer = emit_layout_pointer_bearing_check(blk, &old_bits);
            let classification_changed = blk.icmp_ne(I1, &new_is_pointer, &old_is_pointer);
            let shape_bits = blk.and(I16, &reserved, "2048"); // GC_ARRAY_ELEMENT_SHAPE
            let has_element_shape = blk.icmp_ne(I16, &shape_bits, "0");
            let pointer_over_pointer_noted = blk.and(I1, &new_is_pointer, &has_element_shape);
            // The third reason to note, an ADD into an Array with a claim, is
            // decided below, behind the hole test.
            blk.or(I1, &classification_changed, &pointer_over_pointer_noted)
        };
        let note_idx = ctx.new_block(&format!("{}.laynote", block_prefix));
        let note_done_idx = ctx.new_block(&format!("{}.laynote.done", block_prefix));
        let note_label = ctx.block_label(note_idx);
        let note_done_label = ctx.block_label(note_done_idx);
        let unchanged_idx = ctx.new_block(&format!("{}.laynote.unchanged", block_prefix));
        let claim_idx = ctx.new_block(&format!("{}.laynote.add", block_prefix));
        let unchanged_label = ctx.block_label(unchanged_idx);
        let claim_label = ctx.block_label(claim_idx);
        ctx.block()
            .cond_br(&note_needed, &note_label, &unchanged_label);
        // An ADD (the old word is a hole) creates an element the note must
        // record, whatever its classification: an Array that claims
        // all-pointer elements (0x2000) or a proven element shape (0x0800)
        // must hear about a scalar or foreign object landing in it. Only an
        // add reads the claim bits; an overwrite pays the one compare.
        ctx.current_block = unchanged_idx;
        {
            let blk = ctx.block();
            let old_hole = blk.icmp_eq(I64, &old_bits, crate::nanbox::TAG_HOLE_I64);
            blk.cond_br(&old_hole, &claim_label, &note_done_label);
        }
        ctx.current_block = claim_idx;
        {
            let blk = ctx.block();
            let reserved = emit_array_reserved(blk, &arr_handle);
            let claim_bits = blk.and(I16, &reserved, "10240"); // 0x2800
            let has_claim = blk.icmp_ne(I16, &claim_bits, "0");
            blk.cond_br(&has_claim, &note_label, &note_done_label);
        }
        ctx.current_block = note_idx;
        // An append is noted at `idx == length`, the note's append position:
        // it describes the array with this element in it, and the store and
        // the length below follow without a call.
        emit_layout_note_slot_aware_on_block(
            ctx.block(),
            &arr_handle,
            idx_i32,
            &value_bits,
            &old_bits,
        );
        ctx.block().br(&note_done_label);
        ctx.current_block = note_done_idx;
    }
    // From here to the length write: no call. Only an add can move the length,
    // and of the adds only the one at it (the hole arm above admitted no
    // other key past it).
    {
        let add_idx = ctx.new_block(&format!("{}.publish", block_prefix));
        let append_idx = ctx.new_block(&format!("{}.append", block_prefix));
        let stored_idx = ctx.new_block(&format!("{}.stored", block_prefix));
        let add_label = ctx.block_label(add_idx);
        let append_label = ctx.block_label(append_idx);
        let stored_label = ctx.block_label(stored_idx);
        {
            let blk = ctx.block();
            // The slot write alone: its bookkeeping ran above.
            emit_jsvalue_slot_store_on_block(
                blk,
                &element_ptr,
                stored,
                SlotUpkeep {
                    layout_parent_bits: &arr_handle,
                    slot_index: idx_i32,
                    layout_note_needed: false,
                    barrier_parent_bits: &arr_handle,
                    slot_addr: &element_addr,
                    write_barrier_needed: false,
                },
            );
            let was_hole = blk.icmp_eq(I64, &old_bits, crate::nanbox::TAG_HOLE_I64);
            blk.cond_br(&was_hole, &add_label, &stored_label);
        }
        ctx.current_block = add_idx;
        {
            let blk = ctx.block();
            let arr_ptr = blk.inttoptr(I64, &arr_handle);
            let length = blk.load(I32, &arr_ptr);
            let at_length = blk.icmp_eq(I32, idx_i32, &length);
            blk.cond_br(&at_length, &append_label, &stored_label);
        }
        ctx.current_block = append_idx;
        {
            let blk = ctx.block();
            let next = blk.add(I32, idx_i32, "1");
            let arr_ptr = blk.inttoptr(I64, &arr_handle);
            // GC_STORE_AUDIT(POINTER_FREE): the length word is an integer.
            blk.store(I32, &next, &arr_ptr);
        }
        super::store_census::bump(ctx, super::store_census::ELEM_STORE_APPEND);
        ctx.block().br(&stored_label);
        ctx.current_block = stored_idx;
    }
    // The guard word excluded element descriptors and the slot is below
    // length (an own value, a hole fill proved below length, or an append
    // that published its length): the frontier row of EK §3.1.
    ctx.note_ek_frontier(&arr_handle, idx_i32, &value_bits);
    let fast_end = ctx.current_block_label();
    ctx.block().br(&merge_label);

    ctx.current_block = slow_idx;
    super::store_census::bump(ctx, super::store_census::ELEM_STORE_GUARD_MISS);
    super::store_census::bump(ctx, super::store_census::ELEM_STORE_FALLBACK);
    let kept = fallback(ctx)?;
    let slow_end = ctx.current_block_label();
    let returns = !ctx.block().is_terminated();
    if returns {
        ctx.block().br(&merge_label);
    }
    ctx.current_block = merge_idx;
    if !returns || kept == val_double {
        return Ok(val_double.to_owned());
    }
    let mut incoming = vec![(val_double, fast_end.as_str()), (&kept, slow_end.as_str())];
    if let Some(label) = &number_end {
        incoming.push((val_double, label));
    }
    Ok(ctx.block().phi(DOUBLE, &incoming))
}

#[cfg(test)]
#[path = "index_append_grow_tests.rs"]
mod append_grow_tests;

#[cfg(test)]
mod tests {
    use perry_hir::{Expr, Stmt, types::Type};

    fn abrupt_derived_class() -> perry_hir::Class {
        perry_hir::Class {
            id: 91,
            name: "AbruptDerived".into(),
            type_params: vec![],
            extends: None,
            extends_name: Some("Map".into()),
            native_extends: None,
            extends_expr: None,
            heritage_lexically_shadowed: false,
            fields: vec![],
            constructor: Some(perry_hir::Function {
                byte_offset: 0,
                id: 92,
                name: "AbruptDerived_constructor".into(),
                type_params: vec![],
                params: vec![],
                return_type: Type::Any,
                body: vec![],
                is_async: false,
                is_generator: false,
                is_strict: true,
                is_exported: false,
                captures: vec![],
                decorators: vec![],
                was_plain_async: false,
                was_unrolled: false,
                construct_only: false,
            }),
            methods: vec![],
            getters: vec![],
            setters: vec![],
            static_accessor_names: vec![],
            static_accessor_fn_ids: vec![],
            computed_members: vec![],
            static_fields: vec![],
            static_methods: vec![],
            decorators: vec![],
            is_exported: false,
            aliases: vec![],
            is_nested: false,
            decl_stmt: None,
            alloc_width_hint: 0,
            specialized_from: None,
        }
    }

    fn store_ir(value: Expr, ty: Type) -> String {
        let unknown_receiver = matches!(ty, Type::Any);
        let mut module = perry_hir::Module::new("terminated_guarded_store");
        module.init = vec![Stmt::Let {
            lexical: false,
            byte_offset: 0,
            id: 1,
            name: "items".into(),
            ty,
            mutable: true,
            // A module binding initialised with an array literal is proven an
            // array for every reader (collectors::definite_init), which takes
            // the array arm; the unknown-receiver arm needs a binding that is
            // not.
            init: Some(if unknown_receiver {
                Expr::Undefined
            } else {
                Expr::Array(vec![], None)
            }),
        }];
        module.classes.push(abrupt_derived_class());
        module.functions.push(perry_hir::Function {
            byte_offset: 0,
            id: 2,
            name: "store".into(),
            type_params: vec![],
            params: vec![],
            return_type: Type::Any,
            body: vec![Stmt::Expr(Expr::IndexSet {
                object: Box::new(Expr::LocalGet(1)),
                index: Box::new(Expr::Integer(0)),
                value: Box::new(value),
                element_offset: 0,
                byte_offset: 0,
                byte_end: 0,
            })],
            is_async: false,
            is_generator: false,
            is_strict: true,
            is_exported: false,
            captures: vec![],
            decorators: vec![],
            was_plain_async: false,
            was_unrolled: false,
            construct_only: false,
        });
        String::from_utf8(
            crate::compile_module(&module, crate::temp_root_coverage::entry_opts())
                .expect("store module compiles"),
        )
        .unwrap()
    }

    // `new C()` where `C extends Map` and its constructor never calls
    // `super()` is statically abrupt: the inlined constructor lowers to
    // `js_throw_reference_error_this_before_super` + `unreachable`
    // (`lower_call/new.rs`; a builtin base keeps the constructor inline). The
    // store after such an operand is emitted as dead code rather than skipped;
    // the `is_terminated` guards above stay as the defense. Either way the
    // emitted module must parse and verify.
    #[test]
    fn throwing_operand_store_emits_valid_ir() {
        for (ty, block) in [
            (Type::Array(Box::new(Type::Any)), "idxset.recv_global.deref"),
            (Type::Any, "tav.set.fast"),
        ] {
            let live = store_ir(Expr::Number(42.0), ty.clone());
            assert!(live.contains(block), "store arm {block} not exercised");
            let dead = store_ir(
                Expr::New {
                    byte_end: 0,
                    class_name: "AbruptDerived".into(),
                    args: vec![],
                    type_args: vec![],
                    byte_offset: 0,
                    cap_args_appended: 0,
                },
                ty,
            );
            let throw = dead
                .find("call double @js_throw_reference_error_this_before_super(")
                .unwrap_or_else(|| panic!("{block}: the abrupt operand must throw:\n{dead}"));
            assert!(
                dead[throw..].lines().nth(1).map(str::trim) == Some("unreachable"),
                "{block}: the throw must terminate its block:\n{dead}"
            );
            let llvm = inkwell::context::Context::create();
            let parsed = crate::inprocess::parse_ir_text(&llvm, &dead, block)
                .unwrap_or_else(|e| panic!("{block}: {e:#}\n{dead}"));
            parsed
                .verify()
                .unwrap_or_else(|e| panic!("{block}: LLVM verifier: {}\n{dead}", e.to_string()));
        }
    }
}
