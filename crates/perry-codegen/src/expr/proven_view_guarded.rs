//! **Guarded** element access for storage-proven typed-array views: any key
//! that is a Number, a BigInt or `undefined`, and any value, with one run-time
//! test in front of the bare element load or store.
//!
//! `expr/proven_view_access.rs` serves a proven view only when the index is
//! statically an exact i32 (`index_is_exact_i32_shape`) and, for an integer
//! kind, the stored value is statically ToInt32-exact. A key read back from a
//! typed array (`let k = perm[0]; perm[k]`), a decremented copy of one, or a
//! stored element (`perm[i] = perm[j]`) is none of those, because an element
//! read is `undefined` when out of bounds. Those accesses used to leave the
//! proven tier for the kind-cache path or a runtime call. Here the receiver
//! keeps everything the proven tier knows (kind, data pointer, immutable
//! length) and the index and value are tested at run time:
//!
//! ```text
//!   in  = d >= 0 && d < len              ; ordered: NaN and every NaN-box fail
//!   i   = fptosi(in ? d : 0)             ; never poison
//!   ok  = in && sitofp(i) == d           ; exact integer; -0 is element 0
//!   (store) ok &&= value is a plain double or `undefined`
//!   ok:   bare element load / store      (ToInt32 or float store, exact)
//!   else: js_dyn_index_get / js_dyn_index_set_strict, the complete [[Get]] /
//!         [[Set]]: out of bounds, fractional, NaN, negative, `undefined`
//!         keys, and values needing a full ToNumber
//! ```
//!
//! ## Why the exit cannot invalidate the cached pointer
//!
//! The view caches its data pointer, and observing `.buffer` rebinds a plain
//! typed array onto a fresh `ArrayBuffer`, after which that pointer is stale.
//! A runtime-key access whose key could be the string `"buffer"` (or an
//! object converting to it) therefore invalidates the view in `index_get.rs`.
//! This tier admits only keys proven to be a Number, a BigInt or `undefined`
//! (`collectors/numeric_key_locals.rs`). A numeric key is an integer index the
//! typed array answers itself, never via its prototype; `undefined` is the
//! ordinary key `"undefined"`, the same class as `ta.foo`. None of them names
//! the `buffer` getter, so the exit leaves the view valid.
//!
//! ## NativeArena views
//!
//! A view of a `NativeArena` takes the same access. Its data pointer and
//! length never change, but `dispose()` frees the bytes, possibly behind a call
//! or on a loop's back edge, where no compile-time state sees it. So `ok` also
//! tests the DETACHED bit of the owner, after the operands ran: a disposed
//! arena takes the exit, which throws. An access with a proven integer key and
//! the bulk operations make the same test ([`require_arena_alive`]).
//!
//! ## Value semantics
//!
//! TypedArraySetElement converts the value with ToNumber before the bounds
//! test. For a plain double and for `undefined` (NaN) that conversion has no
//! side effects, so doing it inline and handing the ORIGINAL value to the
//! runtime on a miss converts it exactly once on every path. Any other value
//! (a string, boolean, object with `valueOf`, BigInt, an int32 box) takes the
//! runtime path before anything is converted. Integer kinds store ToInt32 of
//! the Number (`undefined` and NaN store 0), float kinds store the Number
//! (`undefined` stores NaN). Uint8ClampedArray keeps its runtime clamp.

use crate::expr::record_value::AccessRecord;
use anyhow::Result;
use perry_hir::Expr;

use super::proven_view_access::{
    emit_elem_load_f64, emit_proven_view_store, load_data_and_len, proven_view_receiver,
};
use super::{FnCtx, attach_buffer_view_facts, is_numeric_expr};
use crate::collectors::numeric_key_locals::{KeyLeaves, expr_is_numeric_key};
use crate::nanbox::TAG_UNDEFINED;
use crate::native_value::{BoundsState, BufferAccessMode, BufferElem, LoweredValue};
use crate::rooting;
use crate::types::{DOUBLE, I1, I32, I64};

/// The canonical quiet NaN, `ToNumber(undefined)`.
const CANONICAL_NAN_BITS: u64 = 0x7FF8_0000_0000_0000;

fn undefined_literal() -> String {
    crate::nanbox::double_literal(f64::from_bits(TAG_UNDEFINED))
}

/// `index` always evaluates to a Number, a BigInt or `undefined`.
pub(crate) fn index_is_numeric_key(ctx: &FnCtx<'_>, index: &Expr) -> bool {
    let number = |e: &Expr| is_numeric_expr(ctx, e);
    let key_local = |id: u32| ctx.native_facts.numeric_key_locals().contains(&id);
    let owned_view = |id: u32| ctx.known_noalias_buffer_locals.contains(&id);
    expr_is_numeric_key(
        index,
        &KeyLeaves {
            number: &number,
            key_local: &key_local,
            owned_view: &owned_view,
        },
    )
}

/// The receiver and key gates shared by the load and the store.
fn guarded_view_for(
    ctx: &FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> Option<(u32, crate::native_value::BufferViewSlot)> {
    let (id, view) =
        proven_view_receiver(ctx, object).or_else(|| arena_view_receiver(ctx, object))?;
    index_is_numeric_key(ctx, index).then_some((id, view))
}

/// `object` is a local view of a NativeArena that nothing recorded a hazard
/// for (an escape, an alias, a disposal). Only the guarded tier may use it: the
/// other tiers of this family do not test for disposal.
pub(crate) fn arena_view_receiver(
    ctx: &FnCtx<'_>,
    object: &Expr,
) -> Option<(u32, crate::native_value::BufferViewSlot)> {
    let Expr::LocalGet(id) = object else {
        return None;
    };
    let view = ctx.receiver_descriptors.buffer_view(id)?;
    (!ctx.disable_buffer_fast_path
        && view.native_owned.is_some()
        && view.pointer_state.is_stable()
        && view.alias.allows_noalias()
        && view.scope_idx.is_some()
        && !ctx.buffer_hazard_reasons.contains_key(id)
        && !ctx.closure_captures.contains_key(id))
    .then(|| (*id, view.clone()))
}

/// For an arena view, whether its arena is not disposed now.
fn arena_alive(
    ctx: &mut FnCtx<'_>,
    view: &crate::native_value::BufferViewSlot,
) -> Option<String> {
    let native = view.native_owned.as_ref()?;
    // The header is no element of any view. Saying so lets LLVM move this test
    // out of a loop that stores elements and calls nothing.
    let apart = view.scope_idx.map_or_else(String::new, |scope| {
        format!(", !alias.scope !{0}, !noalias !{0}", scope + 1)
    });
    let blk = ctx.block();
    let owner = blk.load(I64, &native.owner_slot);
    let header_addr = blk.sub(I64, &owner, &crate::runtime_abi::GC_HEADER_SIZE.to_string());
    let header_ptr = blk.inttoptr(I64, &header_addr);
    let header = blk.fresh_reg();
    blk.emit_raw(format!("{header} = load i64, ptr {header_ptr}{apart}"));
    let detached = u64::from(crate::runtime_abi::BYTES_DETACHED) << 16;
    let detached = blk.and(I64, &header, &detached.to_string());
    Some(blk.icmp_eq(I64, &detached, "0"))
}

/// `ok`, and for an arena view also that its arena is not disposed.
fn and_arena_alive(
    ctx: &mut FnCtx<'_>,
    view: &crate::native_value::BufferViewSlot,
    ok: String,
) -> String {
    match arena_alive(ctx, view) {
        Some(alive) => ctx.block().and(I1, &ok, &alive),
        None => ok,
    }
}

/// Go on only while the arena of `view` is not disposed; otherwise throw what
/// the runtime access of local `id` throws. Every native access of an arena
/// view that has no runtime arm of its own calls this, after its operands ran.
pub(crate) fn require_arena_alive(
    ctx: &mut FnCtx<'_>,
    id: u32,
    view: &crate::native_value::BufferViewSlot,
) -> Result<()> {
    let Some(alive) = arena_alive(ctx, view) else {
        return Ok(());
    };
    let alive_idx = ctx.new_block("arena.alive");
    let disposed_idx = ctx.new_cold_block("arena.disposed");
    let alive_label = ctx.block_label(alive_idx);
    let disposed_label = ctx.block_label(disposed_idx);
    ctx.block().cond_br(&alive, &alive_label, &disposed_label);
    ctx.current_block = disposed_idx;
    let view_box = crate::expr::lower_expr(ctx, &Expr::LocalGet(id))?;
    ctx.block().call(
        DOUBLE,
        "js_dyn_index_get",
        &[(DOUBLE, &view_box), (DOUBLE, "0.0")],
    );
    ctx.block().unreachable();
    ctx.current_block = alive_idx;
    Ok(())
}

/// Emit the exact in-bounds index test on `idx_d` (any JS value as a double)
/// and return `(ok, idx_i32)`. `idx_i32` is meaningful only where `ok` holds.
fn emit_exact_index_test(ctx: &mut FnCtx<'_>, idx_d: &str, len: &str) -> (String, String) {
    let blk = ctx.block();
    let len_d = blk.uitofp(I32, len, DOUBLE);
    let ge0 = blk.fcmp("oge", idx_d, "0.0");
    let lt_len = blk.fcmp("olt", idx_d, &len_d);
    let in_range = blk.and(I1, &ge0, &lt_len);
    // `fptosi` of an out-of-range double is poison; convert only a value the
    // range test admitted.
    let safe = blk.select(I1, &in_range, DOUBLE, idx_d, "0.0");
    let idx_i32 = blk.fptosi(DOUBLE, &safe, I32);
    let back = blk.sitofp(I32, &idx_i32, DOUBLE);
    let exact = blk.fcmp("oeq", &back, idx_d);
    let ok = blk.and(I1, &in_range, &exact);
    (ok, idx_i32)
}

/// `object[index]` on a proven view with a numeric-key index. Returns the JS
/// value double.
pub(crate) fn try_lower_proven_view_guarded_load(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
) -> Result<Option<String>> {
    let Some((id, view)) = guarded_view_for(ctx, object, index) else {
        return Ok(None);
    };
    rooting::with_operands_rooted(ctx, &[object, index], |ctx, vals| {
        if ctx.block().is_terminated() {
            return Ok(Some(undefined_literal()));
        }
        let (obj_box, idx_d) = (&vals[0], &vals[1]);
        let (data_ptr, len) = load_data_and_len(ctx, &view);
        let (ok, idx_i32) = emit_exact_index_test(ctx, idx_d, &len);
        let ok = and_arena_alive(ctx, &view, ok);

        let load_idx = ctx.new_block("pview.gget.load");
        let slow_idx = ctx.new_cold_block("pview.gget.slow");
        let merge_idx = ctx.new_block("pview.gget.merge");
        let load_label = ctx.block_label(load_idx);
        let slow_label = ctx.block_label(slow_idx);
        let merge_label = ctx.block_label(merge_idx);
        ctx.block().cond_br(&ok, &load_label, &slow_label);

        ctx.current_block = load_idx;
        let load_val = emit_elem_load_f64(ctx, &view, &data_ptr, &idx_i32);
        let load_end = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = slow_idx;
        let slow_val = ctx.block().call(
            DOUBLE,
            "js_dyn_index_get",
            &[(DOUBLE, obj_box), (DOUBLE, idx_d)],
        );
        let slow_end = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = merge_idx;
        let result = ctx.block().phi(
            DOUBLE,
            &[
                (load_val.as_str(), load_end.as_str()),
                (slow_val.as_str(), slow_end.as_str()),
            ],
        );
        let lowered = LoweredValue::js_value(result.clone());
        ctx.record_lowered_value_with_access_mode(
            "TypedArrayGet",
            Some(id),
            "TypedArrayGet.proven_view_guarded",
            &lowered,
            AccessRecord {
                bounds_state: Some(BoundsState::Guarded {
                    guard_id: "proven_view_guarded_index".to_string(),
                }),
                alias_state: Some(view.alias.clone()),
                access_mode: Some(BufferAccessMode::CheckedNative),
                materialization_reason: None,
                emitted_inbounds: false,
                emitted_noalias: false,
                notes: vec!["proven_view=guarded_inline; exit=js_dyn_index_get".to_string()],
            },
        );
        attach_buffer_view_facts(ctx, &view);
        Ok(Some(result))
    })
}

/// `object[index] = value` on a proven view with a numeric-key index and any
/// value. Returns the assignment's value, as the exit kept it: the exit can
/// run program code that moves `value`.
pub(crate) fn try_lower_proven_view_guarded_store(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    index: &Expr,
    value: &Expr,
    strict: bool,
) -> Result<Option<String>> {
    let Some((id, view)) = guarded_view_for(ctx, object, index) else {
        return Ok(None);
    };
    if matches!(view.elem, BufferElem::U8Clamped) {
        return Ok(None);
    }
    let value_is_number = is_numeric_expr(ctx, value);
    rooting::with_operands_rooted(ctx, &[object, index, value], |ctx, vals| {
        // An operand that throws leaves the block terminated; open no blocks
        // on values dropped after the terminator (#11450).
        if ctx.block().is_terminated() {
            return Ok(Some(undefined_literal()));
        }
        let (obj_box, idx_d, val_d) = (&vals[0], &vals[1], &vals[2]);
        let (data_ptr, len) = load_data_and_len(ctx, &view);
        let (idx_ok, idx_i32) = emit_exact_index_test(ctx, idx_d, &len);
        let idx_ok = and_arena_alive(ctx, &view, idx_ok);
        let (ok, number) = if value_is_number {
            (idx_ok, val_d.clone())
        } else {
            let blk = ctx.block();
            let bits = blk.bitcast_double_to_i64(val_d);
            // Sign-closed: a HANDLE_TAG object must not store as its NaN bits.
            let plain = crate::codegen::emit_plain_number_bits_test(blk, &bits);
            let undef = blk.icmp_eq(I64, &bits, &TAG_UNDEFINED.to_string());
            let convertible = blk.or(I1, &plain, &undef);
            let nan = crate::nanbox::double_literal(f64::from_bits(CANONICAL_NAN_BITS));
            let number = blk.select(I1, &undef, DOUBLE, &nan, val_d);
            (blk.and(I1, &idx_ok, &convertible), number)
        };

        let store_idx = ctx.new_block("pview.gset.store");
        let slow_idx = ctx.new_cold_block("pview.gset.slow");
        let merge_idx = ctx.new_block("pview.gset.merge");
        let store_label = ctx.block_label(store_idx);
        let slow_label = ctx.block_label(slow_idx);
        let merge_label = ctx.block_label(merge_idx);
        ctx.block().cond_br(&ok, &store_label, &slow_label);

        ctx.current_block = store_idx;
        let native = match view.elem {
            BufferElem::F32 | BufferElem::F64 => LoweredValue::f64(number),
            // ToInt32, then the store narrows: bit-identical to the runtime
            // `store_at`'s `to_uint32_bits(value) as <width>`.
            _ => LoweredValue::i32(ctx.toint32_wrap(&number)),
        };
        emit_proven_view_store(ctx, &view, &data_ptr, &idx_i32, &native);
        let store_end = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = slow_idx;
        let strict_flag = if strict { "1" } else { "0" };
        let kept = ctx.block().call(
            DOUBLE,
            "js_dyn_index_set_strict",
            &[
                (DOUBLE, obj_box),
                (DOUBLE, idx_d),
                (DOUBLE, val_d),
                (I32, strict_flag),
            ],
        );
        let slow_end = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = merge_idx;
        let result = if value_is_number {
            val_d.clone()
        } else {
            ctx.block()
                .phi(DOUBLE, &[(val_d, &store_end), (&kept, &slow_end)])
        };
        let lowered = LoweredValue::js_value(result.clone());
        ctx.record_lowered_value_with_access_mode(
            "TypedArraySet",
            Some(id),
            "TypedArraySet.proven_view_guarded",
            &lowered,
            AccessRecord {
                bounds_state: Some(BoundsState::Guarded {
                    guard_id: "proven_view_guarded_index".to_string(),
                }),
                alias_state: Some(view.alias.clone()),
                access_mode: Some(BufferAccessMode::CheckedNative),
                materialization_reason: None,
                emitted_inbounds: false,
                emitted_noalias: false,
                notes: vec!["proven_view=guarded_inline; exit=js_dyn_index_set_strict".to_string()],
            },
        );
        attach_buffer_view_facts(ctx, &view);
        Ok(Some(result))
    })
}
