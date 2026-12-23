//! DateNew..ClassRef precursor.
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.
//!
//! # Layer 1 migrated module (#7615, slice 1b)
//!
//! Nothing in here names `expr::temp_root`; every operand that is live across
//! the lowering of a sibling goes through [`crate::rooting`], which lowers the
//! group left to right with each already-evaluated value rooted across the ones
//! that follow, re-reads them below the last collection point, and owns the
//! release on every path out including `?`.
//! `crate::rooting::migration_ledger` fails the build if this module reaches
//! back into the raw API.
//!
//! A single-operand arm keeps its plain `lower_expr` call, as the template
//! module (`expr/url_main.rs`, #7617) does: with nothing lowered after it there
//! is no window and `operand_protection` would answer `Reuse`.
//!
//! ## What the migration found
//!
//! The marquee window is `arr.find(cb)` and its three siblings
//! (`findIndex`/`findLast`/`findLastIndex`): the array was lowered first and
//! held in a register while the callback was lowered, and a callback literal is
//! a `js_closure_new` — an allocation, in the single most common shape this
//! family is written in. Same for `Object.is(a, b)`, `Object.hasOwn(o, k)`,
//! `path.matchesGlob(p, pat)`, the `Map`/`Set` positional readers, the
//! multi-argument `new Date(...)` (each component live across the next), the
//! three-operand `NativeArenaView` / `NativePodView` and the polymorphic
//! `u8[k] = v` store.
//!
//! ## The index arms need a re-read point this module controls
//!
//! `u8[i]` and `buf[i]` lower the receiver with `lower_expr` and the index with
//! [`lower_index_i32`], which picks between an `i32` fast path and a `double`
//! plus `fptosi`. The receiver is live across that choice, but handing the index
//! to `with_operands_rooted` would force every such read back onto the NaN-boxed
//! path. [`crate::rooting::with_operands_rooted_across`] exists for exactly this
//! shape and arrived with these callers: the group is rooted before the
//! caller-controlled lowering and re-read after it.
//!
//! ## Not claimed
//!
//! `lower_buffer_load` / `lower_buffer_store` / `lower_expr_as_i32` lower their
//! own operands, in modules this slice does not migrate; the arms here call them
//! with no GC-managed register live, which is why they are left alone rather
//! than wrapped.

use anyhow::{anyhow, bail, Result};
use perry_hir::types::Type as HirType;
use perry_hir::Expr;

use crate::nanbox::double_literal;
use crate::native_value::{
    layout_runtime_id, BoundsState, BufferAccessMode, LoweredValue, MaterializationReason,
    NativeRep, PodLayoutManifest, SemanticKind,
};
use crate::rooting;
use crate::type_analysis::is_numeric_expr;
use crate::types::{DOUBLE, I32, I64, PTR};

use super::{
    buffer_access_materialization_reason, can_lower_expr_as_i32, i32_bool_to_nanbox,
    lower_buffer_load, lower_buffer_store, lower_expr, lower_expr_as_i32, materialize_js_value,
    nanbox_pointer_inline, nanbox_string_inline, unbox_to_i64, BufferAccessSpec, FnCtx,
};

// #6996: ONE integer-array-index proof, shared with `expr::index_get`. This
// was a verbatim copy of that function -- same arms, same thresholds, its
// `BitAnd` arm being the inlined body of `bitand_has_nonnegative_i32_mask`.
// The copy had to go: `expr::shadow_slot`'s temp-root gate proves a
// `Uint8ArrayGet` is non-pointer by asserting that THIS proof routes the read
// to a byte accessor, so two copies that could drift apart would make the gate
// unsound the moment one of them was edited.
use super::index_get::numeric_index_has_integer_array_index_proof;

/// `for (const [k, v] of map)` entry read, inline.
///
/// Each iteration of the desugared loop read its key and its value through
/// `js_map_entry_key_at` / `js_map_entry_value_at`, and each of those
/// resolved the receiver again (`clean_map_ptr`: tag, magnitude, header,
/// subclass redirect) to read one word of a flat buffer — two calls and two
/// resolutions per entry, 0.8% of an ECS frame on its per-frame grouping
/// map. The lowering here decides the common receiver from the same facts the
/// resolver would establish — a NaN-boxed heap pointer above the handle band
/// whose header is `GC_TYPE_MAP` and not forwarded — re-reads `size` and
/// `entries` on every read (the body may `set`/`delete` and grow or compact
/// the buffer, and the receiver itself is re-read from its root by the
/// rooted-operand group), bounds-checks the index, and loads the slot. Every
/// other shape — a subclass instance, a plain object, an out-of-range or
/// negative index, an unpublished handle — takes the runtime helper exactly
/// as before, so the two paths are equivalent by construction.
/// Byte offset of `MapHeader::used`, the raw extent the inline entry read is
/// bounded by (the for-of cursor only ever yields a live raw index below it).
///
/// `perry-codegen` does not depend on `perry-runtime`, so nothing binds this
/// literal to the struct it describes. The runtime pins the offset with an
/// `offset_of!` assertion, which catches a field REORDER — but the natural fix
/// for that assertion is to update its expected value, which leaves this string
/// stale and still compiling, and generated code would then load the wrong word
/// of the header. `map_header_used_offset_is_what_codegen_assumes` ties the two
/// together by reading the runtime source, exactly as `hot_tls.rs` does.
const MAP_HEADER_USED_OFFSET: &str = "32";

fn lower_map_entry_at_inline(
    ctx: &mut FnCtx<'_>,
    m_box: &str,
    i_dbl: &str,
    runtime_fn: &str,
    value_slot: bool,
) -> Result<String> {
    use crate::nanbox::POINTER_TAG_TOP16_I64;
    use crate::types::{I1, I8};
    const HANDLE_BAND_TOP: &str = crate::expr::receiver_range::HANDLE_BAND_TOP_LITERAL;
    const GC_TYPE_MAP: &str = "8";
    const GC_FLAG_FORWARDED: &str = "128";
    let stem = if value_slot {
        "map_entry_value"
    } else {
        "map_entry_key"
    };
    let head_idx = ctx.new_block(&format!("{stem}.head"));
    let fast_idx = ctx.new_block(&format!("{stem}.fast"));
    let slow_idx = ctx.new_block(&format!("{stem}.slow"));
    let merge_idx = ctx.new_block(&format!("{stem}.merge"));
    let head_label = ctx.block_label(head_idx);
    let fast_label = ctx.block_label(fast_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);

    // A heap pointer above the handle band, before any header is read.
    let (m_handle, i_i32) = {
        let blk = ctx.block();
        let m_handle = unbox_to_i64(blk, m_box);
        let i_i32 = blk.fptosi(DOUBLE, i_dbl, I32);
        let bits = blk.bitcast_double_to_i64(m_box);
        let top16 = blk.lshr(I64, &bits, "48");
        let is_pointer = blk.icmp_eq(I64, &top16, POINTER_TAG_TOP16_I64);
        let above_band = blk.icmp_ugt(I64, &m_handle, HANDLE_BAND_TOP);
        let plausible = blk.and(I1, &is_pointer, &above_band);
        // ILP32 (wasm32 WASI): the header reads below use LP64 offsets
        // (`MAP_HEADER_USED_OFFSET`, an i64 `entries`); every read takes the
        // runtime helper instead, and LLVM drops the dead fast path (#11378).
        let plausible = if crate::codegen::helpers::ilp32_target() {
            "false".to_string()
        } else {
            plausible
        };
        blk.cond_br(&plausible, &head_label, &slow_label);
        (m_handle, i_i32)
    };
    // The header: a live (not forwarded) genuine Map; the index in range of
    // the live size.
    ctx.current_block = head_idx;
    {
        let blk = ctx.block();
        let type_addr = blk.sub(I64, &m_handle, "8");
        let type_ptr = blk.inttoptr(I64, &type_addr);
        let obj_type = blk.load(I8, &type_ptr);
        let is_map = blk.icmp_eq(I8, &obj_type, GC_TYPE_MAP);
        let flags_addr = blk.sub(I64, &m_handle, "7");
        let flags_ptr = blk.inttoptr(I64, &flags_addr);
        let gc_flags = blk.load(I8, &flags_ptr);
        let forwarded = blk.and(I8, &gc_flags, GC_FLAG_FORWARDED);
        let live = blk.icmp_eq(I8, &forwarded, "0");
        // The index is a LIVE raw index by construction: it comes from
        // `js_map_cursor_next`, and the for-of desugars in perry-hir are the
        // only producers of these reads. So the read is bounded by the raw
        // extent `used`, not the live `size`, and holes need no admission
        // check — the cursor already stepped over them.
        let used_addr = blk.add(I64, &m_handle, MAP_HEADER_USED_OFFSET);
        let used_ptr = blk.inttoptr(I64, &used_addr);
        let used = blk.load(I32, &used_ptr);
        let in_range = blk.icmp_ult(I32, &i_i32, &used);
        let a = blk.and(I1, &is_map, &live);
        let admitted = blk.and(I1, &a, &in_range);
        blk.cond_br(&admitted, &fast_label, &slow_label);
    }
    ctx.current_block = fast_idx;
    let (fast_value, fast_pred) = {
        let blk = ctx.block();
        let entries_addr = blk.add(I64, &m_handle, "8");
        let entries_ptr = blk.inttoptr(I64, &entries_addr);
        let entries = blk.load(I64, &entries_ptr);
        let index = blk.zext(I32, &i_i32, I64);
        let entry_offset = blk.shl(I64, &index, "4");
        let key_addr = blk.add(I64, &entries, &entry_offset);
        let slot_addr = if value_slot {
            blk.add(I64, &key_addr, "8")
        } else {
            key_addr
        };
        let slot_ptr = blk.inttoptr(I64, &slot_addr);
        let value = blk.load(DOUBLE, &slot_ptr);
        let pred = blk.label.clone();
        blk.br(&merge_label);
        (value, pred)
    };
    ctx.current_block = slow_idx;
    let (slow_value, slow_pred) = {
        let blk = ctx.block();
        let value = blk.call(DOUBLE, runtime_fn, &[(I64, &m_handle), (I32, &i_i32)]);
        let pred = blk.label.clone();
        blk.br(&merge_label);
        (value, pred)
    };
    ctx.current_block = merge_idx;
    Ok(ctx.block().phi(
        DOUBLE,
        &[(&fast_value, &fast_pred), (&slow_value, &slow_pred)],
    ))
}

fn lower_index_i32(ctx: &mut FnCtx<'_>, index: &Expr) -> Result<String> {
    if can_lower_expr_as_i32(
        index,
        &ctx.i32_counter_slots,
        ctx.flat_const_arrays,
        &ctx.array_row_aliases,
        ctx.integer_locals,
        &ctx.const_number_locals,
        ctx.clamp3_functions,
        ctx.clamp_u8_functions,
        ctx.integer_returning_functions,
        ctx.i32_identity_functions,
        ctx.unsigned_i32_locals,
    ) {
        lower_expr_as_i32(ctx, index)
    } else {
        let i = lower_expr(ctx, index)?;
        Ok(ctx.block().fptosi(DOUBLE, &i, I32))
    }
}

pub(crate) fn lower_uint8array_get_i32(
    ctx: &mut FnCtx<'_>,
    array: &Expr,
    index: &Expr,
) -> Result<LoweredValue> {
    if let Some(value) = lower_buffer_load(ctx, array, index, BufferAccessSpec::uint8array_get())? {
        return Ok(value);
    }

    // An UNPROVEN key may be a string at runtime: a Buffer is an ordinary
    // object in Node, so `buf[k]` with a non-numeric `k` reads a property (an
    // own expando, else the prototype method), not a byte. Coercing it to i32
    // read byte 0 and yielded `undefined`, which broke the ubiquitous
    // feature-probe `typeof obj[k] === "function"` — mysql2's `MockBuffer`
    // relies on it to neutralize a zero-length Buffer's write methods while
    // sizing each outgoing packet, so the MySQL handshake died with RangeError
    // [ERR_OUT_OF_RANGE].
    //
    // The read is the integer-indexed exotic [[Get]] (10.4.5.4): a canonical
    // numeric string (`"5"`) reads the element, any other key the ordinary
    // [[Get]], which finds the inherited %TypedArray%.prototype accessors
    // (`length`, `byteLength`, `byteOffset`, `buffer`) and Buffer methods.
    // That is the helper the value consumer of this node calls
    // (`lower_expr` of `Uint8ArrayGet`), so `u8[k] | 0` and `u8[k]` agree.
    // The numeric-key `js_object_get_index_polymorphic` answered neither the
    // accessors nor a numeric string on a byte view: `u8["length"] | 0` was 0.
    // The proven-numeric fast paths above are untouched.
    if !is_numeric_expr(ctx, index) {
        let proven = super::ta_element_read::byte_receiver_is_proven(ctx, array);
        let result = rooting::with_operands_rooted(ctx, &[array, index], |ctx, vals| {
            let a = vals[0].clone();
            let key = vals[1].clone();
            let blk = ctx.block();
            if !proven {
                // A declaration alone does not prove the receiver: the boxed
                // [[Get]] keeps its tag, so `null[k]` throws.
                return Ok(blk.call(DOUBLE, "js_dyn_index_get", &[(DOUBLE, &a), (DOUBLE, &key)]));
            }
            let handle = unbox_to_i64(blk, &a);
            Ok(blk.call(
                DOUBLE,
                "js_typed_array_index_get_dynamic",
                &[(I64, &handle), (DOUBLE, &key)],
            ))
        })?;
        return Ok(LoweredValue::js_value(result));
    }

    // A numeric key without an integer-index proof can be fractional or
    // negative (`u8[1.5]`, `u8[k]` with `k` a `number` parameter): it is not
    // an integer index, so the element read is `undefined`, but its ToInt32
    // below read byte `trunc(k)` (`u8[1.5] | 0` was `u8[1]`). Such a key
    // takes the value consumer's lowering of this node (`lower_expr` of
    // `Uint8ArrayGet`: the checked element read, else the integer-indexed
    // [[Get]]), so `u8[k] | 0` and `u8[k]` agree; the ToInt32 bridge is the
    // caller's.
    if !numeric_index_has_integer_array_index_proof(ctx, index) {
        let read = Expr::Uint8ArrayGet {
            element_offset: 0,
            array: Box::new(array.clone()),
            index: Box::new(index.clone()),
        };
        return Ok(LoweredValue::js_value(lower_expr(ctx, &read)?));
    }

    let idx_i32 = lower_index_i32(ctx, index)?;
    let a = lower_expr(ctx, array)?;
    // #10515: admitted owning byte views load inline; misses (and priming)
    // stay on the runtime accessor.
    let byte_i32 = super::u8_buffer_read::emit_u8_cached_get_i32(
        ctx,
        array,
        &a,
        &idx_i32,
        "js_uint8array_get",
    );
    let slow = LoweredValue {
        semantic: SemanticKind::JsNumber,
        rep: NativeRep::I32,
        llvm_ty: I32,
        value: byte_i32,
    };
    ctx.record_lowered_value_with_access_mode(
        "Uint8ArrayGet",
        None,
        "Uint8ArrayGet.slow_path_i32",
        &slow,
        Some(BoundsState::Unknown),
        None,
        Some(BufferAccessMode::DynamicFallback),
        Some(buffer_access_materialization_reason(ctx, array)),
        false,
        false,
        Vec::new(),
    );
    Ok(slow)
}

pub(crate) fn lower_native_pod_view_with_layout(
    ctx: &mut FnCtx<'_>,
    owner: &Expr,
    byte_offset: &Expr,
    count: &Expr,
    layout: &PodLayoutManifest,
) -> Result<String> {
    // The arena owner is live across both the offset's and the count's
    // lowering, and the byte offset across the count's.
    rooting::with_operands_rooted(ctx, &[owner, byte_offset, count], |ctx, vals| {
        let owner_value = vals[0].clone();
        let byte_offset = vals[1].clone();
        let count = vals[2].clone();
        let blk = ctx.block();
        let owner_handle = unbox_to_i64(blk, &owner_value);
        let byte_offset_i64 = blk.fptosi(DOUBLE, &byte_offset, I64);
        let count_i64 = blk.fptosi(DOUBLE, &count, I64);
        let stride_i64 = layout.size.to_string();
        let alignment_i64 = layout.alignment.to_string();
        let layout_id = (layout_runtime_id(&layout.layout_id) as i64).to_string();
        let view = blk.call(
            I64,
            "js_native_pod_view",
            &[
                (I64, &owner_handle),
                (I64, &byte_offset_i64),
                (I64, &count_i64),
                (I64, &stride_i64),
                (I64, &alignment_i64),
                (I64, &layout_id),
            ],
        );
        Ok(nanbox_pointer_inline(blk, &view))
    })
}

pub(crate) fn lower_native_pod_view(
    ctx: &mut FnCtx<'_>,
    owner: &Expr,
    byte_offset: &Expr,
    count: &Expr,
    expected_ty: Option<&HirType>,
    view_type: Option<&HirType>,
) -> Result<String> {
    if let Some(expected_ty) = expected_ty {
        match crate::native_value::layout_for_pod_view_type(ctx, expected_ty) {
            Ok(layout) => {
                return lower_native_pod_view_with_layout(ctx, owner, byte_offset, count, &layout);
            }
            Err(_)
                if view_type.is_some()
                    && matches!(expected_ty, HirType::Any | HirType::Unknown) => {}
            Err(reason) => {
                bail!(
                    "__perry_native_pod_view requires PerryPodView<T> where T resolves to PerryPod<...>: {}",
                    reason
                );
            }
        }
    }

    let Some(view_type) = view_type else {
        bail!("__perry_native_pod_view requires an explicit PerryPodView<T> type annotation");
    };
    let layout = crate::native_value::layout_for_pod_view_type(ctx, view_type).map_err(|reason| {
        anyhow!(
            "__perry_native_pod_view requires PerryPodView<T> where T resolves to PerryPod<...>: {}",
            reason
        )
    })?;
    lower_native_pod_view_with_layout(ctx, owner, byte_offset, count, &layout)
}

pub(crate) fn lower_buffer_index_get_i32(
    ctx: &mut FnCtx<'_>,
    buffer: &Expr,
    index: &Expr,
) -> Result<LoweredValue> {
    if let Some(value) =
        lower_buffer_load(ctx, buffer, index, BufferAccessSpec::buffer_index_get())?
    {
        return Ok(value);
    }

    let idx_i32 = lower_index_i32(ctx, index)?;
    let a = lower_expr(ctx, buffer)?;
    let byte_i32 =
        super::u8_buffer_read::emit_u8_cached_get_i32(ctx, buffer, &a, &idx_i32, "js_buffer_get");
    let slow = LoweredValue {
        semantic: SemanticKind::JsNumber,
        rep: NativeRep::I32,
        llvm_ty: I32,
        value: byte_i32,
    };
    ctx.record_lowered_value_with_access_mode(
        "BufferIndexGet",
        None,
        "BufferIndexGet.slow_path_i32",
        &slow,
        Some(BoundsState::Unknown),
        None,
        Some(BufferAccessMode::DynamicFallback),
        Some(buffer_access_materialization_reason(ctx, buffer)),
        false,
        false,
        Vec::new(),
    );
    Ok(slow)
}

/// The `(array_handle, callback_handle)` pair the four `arr.find*` runtime
/// entry points take, derived from an already-re-read operand group.
///
/// One helper rather than four copies, because the emission ORDER is the thing
/// under test: the receiver's unbox must be below the group's re-read, and
/// `js_validate_array_callback` (#4091, a non-callable callback must raise the
/// spec TypeError before any iteration) must still be emitted between the unbox
/// and the consuming call, exactly where it was.
fn unbox_array_and_callback(ctx: &mut FnCtx<'_>, vals: &[String]) -> (String, String) {
    let blk = ctx.block();
    let arr_handle = unbox_to_i64(blk, &vals[0]);
    let cb_handle = blk.call(I64, "js_validate_array_callback", &[(DOUBLE, &vals[1])]);
    (arr_handle, cb_handle)
}

pub(crate) fn lower(
    ctx: &mut FnCtx<'_>,
    expr: &Expr,
    // #7590: THIS expression's value is discarded (not merely the statement's).
    value_discarded: bool,
) -> Result<String> {
    match expr {
        Expr::BoxedPrimitiveNew {
            kind,
            arg,
            arg_present,
        } => {
            let v = lower_expr(ctx, arg)?;
            match kind {
                perry_hir::BoxedPrimitiveKind::Number => {
                    Ok(ctx
                        .block()
                        .call(DOUBLE, "js_boxed_number_new", &[(DOUBLE, &v)]))
                }
                perry_hir::BoxedPrimitiveKind::Boolean => {
                    Ok(ctx
                        .block()
                        .call(DOUBLE, "js_boxed_boolean_new", &[(DOUBLE, &v)]))
                }
                // `has_arg` is an explicit compile-time flag, not an
                // `undefined`-value sentinel: a present argument that
                // evaluates to `undefined` at runtime (`new String(x)` where
                // `x` holds `undefined`) must still box to `"undefined"`, not
                // the no-arg `""` default — see the `arg_present` doc comment
                // on `Expr::BoxedPrimitiveNew`.
                perry_hir::BoxedPrimitiveKind::String => {
                    let has_arg = if *arg_present { "1" } else { "0" };
                    Ok(ctx.block().call(
                        DOUBLE,
                        "js_boxed_string_new",
                        &[(DOUBLE, &v), (I32, has_arg)],
                    ))
                }
            }
        }
        Expr::DateNew(args) => match args.len() {
            0 => Ok(ctx.block().call(DOUBLE, "js_date_new", &[])),
            1 => {
                let ts = lower_expr(ctx, &args[0])?;
                Ok(ctx
                    .block()
                    .call(DOUBLE, "js_date_new_from_value", &[(DOUBLE, &ts)]))
            }
            _ => {
                // Multi-arg constructor: `new Date(year, month, day?, hour?,
                // minute?, second?, ms?)` in local time. dayjs's parseDate
                // takes this branch with regex-captured string args — see
                // js_date_new_local_components for the coercion path.
                //
                // Those regex-captured components are heap strings, and each one
                // sat in a register while the components after it were lowered.
                let operands: Vec<&Expr> = args.iter().take(7).collect();
                rooting::with_operands_rooted(ctx, &operands, |ctx, rooted| {
                    let mut vals: Vec<String> = rooted.to_vec();
                    // Pad *absent* trailing components with their ECMA-262
                    // default literal (slot 2 `day` → 1, time slots 3-6 → 0)
                    // rather than `undefined`, so the runtime can run a plain
                    // ToNumber on every forwarded slot: a *present* `undefined`
                    // then coerces to NaN (Invalid Date), while a truly-omitted
                    // arg uses its default. Slots: 0 year, 1 month, 2 day,
                    // 3 hour, 4 min, 5 sec, 6 ms.
                    while vals.len() < 7 {
                        let default = if vals.len() == 2 { 1.0 } else { 0.0 };
                        vals.push(double_literal(default));
                    }
                    let blk = ctx.block();
                    let call_args: Vec<(crate::types::LlvmType, &str)> =
                        vals.iter().map(|v| (DOUBLE, v.as_str())).collect();
                    Ok(blk.call(DOUBLE, "js_date_new_local_components", &call_args))
                })
            }
        },

        // -------- arr.find(cb) / findIndex(cb) / findLast(cb) / findLastIndex(cb) --------
        //
        // All four have the same skeleton, and had the same window: the array
        // was lowered first and left in an SSA register while the callback was
        // lowered. A callback literal lowers to `js_closure_new`, so the window
        // allocates in the shape these are almost always written in
        // (`xs.find(x => x.id === id)`). The receiver is now rooted across it and
        // the unbox happens below the re-read.
        Expr::ArrayFind { array, callback } => {
            rooting::with_operands_rooted(ctx, &[array, callback], |ctx, vals| {
                let (arr_handle, cb_handle) = unbox_array_and_callback(ctx, vals);
                Ok(ctx.block().call(
                    DOUBLE,
                    "js_array_find",
                    &[(I64, &arr_handle), (I64, &cb_handle)],
                ))
            })
        }
        Expr::ArrayFindIndex { array, callback } => {
            rooting::with_operands_rooted(ctx, &[array, callback], |ctx, vals| {
                let (arr_handle, cb_handle) = unbox_array_and_callback(ctx, vals);
                let blk = ctx.block();
                let i32_v = blk.call(
                    I32,
                    "js_array_findIndex",
                    &[(I64, &arr_handle), (I64, &cb_handle)],
                );
                Ok(blk.sitofp(I32, &i32_v, DOUBLE))
            })
        }
        Expr::ArrayFindLast { array, callback } => {
            rooting::with_operands_rooted(ctx, &[array, callback], |ctx, vals| {
                let (arr_handle, cb_handle) = unbox_array_and_callback(ctx, vals);
                Ok(ctx.block().call(
                    DOUBLE,
                    "js_array_find_last",
                    &[(I64, &arr_handle), (I64, &cb_handle)],
                ))
            })
        }
        Expr::ArrayFindLastIndex { array, callback } => {
            rooting::with_operands_rooted(ctx, &[array, callback], |ctx, vals| {
                let (arr_handle, cb_handle) = unbox_array_and_callback(ctx, vals);
                let blk = ctx.block();
                let i32_v = blk.call(
                    I32,
                    "js_array_find_last_index",
                    &[(I64, &arr_handle), (I64, &cb_handle)],
                );
                Ok(blk.sitofp(I32, &i32_v, DOUBLE))
            })
        }

        // -------- Object.is, Number.isInteger, etc. --------
        Expr::ObjectIs(a, b) => rooting::with_operands_rooted(ctx, &[a, b], |ctx, vals| {
            let av = vals[0].clone();
            let bv = vals[1].clone();
            Ok(ctx
                .block()
                .call(DOUBLE, "js_object_is", &[(DOUBLE, &av), (DOUBLE, &bv)]))
        }),
        Expr::NumberIsInteger(operand) => {
            // Runtime already returns NaN-tagged TAG_TRUE/TAG_FALSE.
            let v = lower_expr(ctx, operand)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_number_is_integer", &[(DOUBLE, &v)]))
        }

        // -------- Map.clear --------
        Expr::MapClear(map) => super::collection_receiver::lower_collection_clear(
            ctx,
            map,
            super::collection_receiver::ConstructedKind::Map,
        ),

        // -------- Map.entries / Map.keys / Map.values --------
        // All three take a map pointer and return an array pointer.
        // Used by for...of desugaring on Maps.
        Expr::MapEntries(map) | Expr::MapKeys(map) | Expr::MapValues(map) => {
            let m_box = lower_expr(ctx, map)?;
            let blk = ctx.block();
            let m_handle = unbox_to_i64(blk, &m_box);
            let func_name = match expr {
                Expr::MapEntries(_) => "js_map_entries",
                Expr::MapKeys(_) => "js_map_keys",
                Expr::MapValues(_) => "js_map_values",
                _ => unreachable!(),
            };
            let result = blk.call(I64, func_name, &[(I64, &m_handle)]);
            Ok(nanbox_pointer_inline(blk, &result))
        }

        // -------- MapEntryKeyAt / MapEntryValueAt --------
        // Direct flat-array entry access — used by the
        // `for (const [k, v] of mapExpr)` fast path so the loop reads
        // entries straight out of the Map's internal buffer instead of
        // calling `js_map_entries` (which materializes N+1 small Arrays).
        Expr::MapEntryKeyAt { map, idx } | Expr::MapEntryValueAt { map, idx } => {
            let (runtime_fn, value_slot) = match expr {
                // The RAW twins: these nodes are produced only by the for-of
                // desugars, whose cursor yields live raw indices, so the
                // fallback must read raw slots bounded by `used` and never
                // compact. (`js_map_entry_key_at` without `_raw` is the
                // live-index accessor the array-like `map[i]` read uses,
                // which compacts — #9504.)
                Expr::MapEntryKeyAt { .. } => ("js_map_entry_key_raw_at", false),
                Expr::MapEntryValueAt { .. } => ("js_map_entry_value_raw_at", true),
                _ => unreachable!(),
            };
            rooting::with_operands_rooted(ctx, &[map, idx], |ctx, vals| {
                let m_box = vals[0].clone();
                let i_dbl = vals[1].clone();
                lower_map_entry_at_inline(ctx, &m_box, &i_dbl, runtime_fn, value_slot)
            })
        }

        // -------- Set direct-element fast path --------
        // Counterpart to MapEntryValueAt: read the i-th element of a Set
        // without materializing the buffer into an Array. Used by the
        // `for (const x of setExpr)` HIR fast path.
        Expr::SetValueAt { set, idx } => {
            rooting::with_operands_rooted(ctx, &[set, idx], |ctx, vals| {
                let s_box = vals[0].clone();
                let i_dbl = vals[1].clone();
                let blk = ctx.block();
                let s_handle = unbox_to_i64(blk, &s_box);
                let i_i32 = blk.fptosi(DOUBLE, &i_dbl, I32);
                Ok(blk.call(
                    DOUBLE,
                    "js_set_value_raw_at",
                    &[(I64, &s_handle), (I32, &i_i32)],
                ))
            })
        }

        // -------- Set.values (set → array conversion for iteration) --------
        Expr::SetValues(set) => {
            let s_box = lower_expr(ctx, set)?;
            let blk = ctx.block();
            let s_handle = unbox_to_i64(blk, &s_box);
            let result = blk.call(I64, "js_set_to_array", &[(I64, &s_handle)]);
            Ok(nanbox_pointer_inline(blk, &result))
        }

        // -------- Object.isFrozen / isSealed / isExtensible --------
        // Runtime returns f64 already NaN-boxed as TAG_TRUE/TAG_FALSE.
        Expr::ObjectIsFrozen(o) => {
            let v = lower_expr(ctx, o)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_object_is_frozen", &[(DOUBLE, &v)]))
        }
        Expr::ObjectIsSealed(o) => {
            let v = lower_expr(ctx, o)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_object_is_sealed", &[(DOUBLE, &v)]))
        }
        Expr::ObjectIsExtensible(o) => {
            let v = lower_expr(ctx, o)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_object_is_extensible", &[(DOUBLE, &v)]))
        }

        // -------- FuncRef as expression value (function reference) --------
        // When a user function is passed as a value (e.g. `apply(add,
        // 3, 4)`), wrap it in a heap closure so the receiver can call
        // it via `js_closure_callN`. The wrapper function
        // `__perry_wrap_<name>` is emitted by `compile_module` for
        // every user function and has the JS body ABI: it takes
        // `(closure_ptr, this, arg0, arg1, ...)` and forwards the
        // arguments to the underlying function.
        Expr::FuncRef(id) => {
            let wrap_name = ctx.func_names.get(id).map_or_else(
                || crate::codegen::helpers::unknown_func_wrapper_name(ctx.strings.module_prefix()),
                |func_name| format!("__perry_wrap_{func_name}"),
            );
            let blk = ctx.block();
            let wrap_info = blk.fn_info_ref(&wrap_name);
            // FuncRef wrappers always have 0 captures, so we can route
            // through the singleton-cached allocator: the same body info always
            // yields the same ClosureHeader. Eliminates the per-evaluation
            // gc_malloc + gc_check_trigger that was the dominant cost in
            // tight loops which pass a function as a callback.
            let closure_handle = blk.call(I64, "js_closure_alloc_singleton", &[(PTR, &wrap_info)]);
            Ok(nanbox_pointer_inline(blk, &closure_handle))
        }

        // -------- path.extname(p) -> string --------
        Expr::PathExtname(p) => {
            let p_box = lower_expr(ctx, p)?;
            let blk = ctx.block();
            // #7621: `js_path_arg_header`, not `unbox_to_i64` — the plain mask
            // hands an SSO string's inline CHARACTERS to a `*StringHeader`
            // consumer. Single-operand arms need no rooting: the materialising
            // call is immediately followed by the consumer, with nothing
            // between them that can collect.
            let p_handle = blk.call(I64, "js_path_arg_header", &[(DOUBLE, &p_box)]);
            let result = blk.call(I64, "js_path_extname", &[(I64, &p_handle)]);
            Ok(nanbox_string_inline(blk, &result))
        }
        // -------- path.sep / path.delimiter constants --------
        Expr::PathSep => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_path_sep_get", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::PathDelimiter => {
            let blk = ctx.block();
            let h = blk.call(I64, "js_path_delimiter_get", &[]);
            Ok(nanbox_string_inline(blk, &h))
        }
        Expr::PathFormat(o) => {
            let obj_box = lower_expr(ctx, o)?;
            let blk = ctx.block();
            let result = blk.call(I64, "js_path_format", &[(DOUBLE, &obj_box)]);
            Ok(nanbox_string_inline(blk, &result))
        }
        Expr::PathToNamespacedPath(p) => {
            let p_box = lower_expr(ctx, p)?;
            let blk = ctx.block();
            Ok(blk.call(
                DOUBLE,
                "js_path_to_namespaced_path_value",
                &[(DOUBLE, &p_box)],
            ))
        }
        Expr::PathMatchesGlob(p, pat) => {
            rooting::with_operands_rooted(ctx, &[p, pat], |ctx, vals| {
                let p_box = vals[0].clone();
                let pat_box = vals[1].clone();
                let blk = ctx.block();
                let i32_v = blk.call(
                    I32,
                    "js_path_matches_glob_value",
                    &[(DOUBLE, &p_box), (DOUBLE, &pat_box)],
                );
                Ok(i32_bool_to_nanbox(blk, &i32_v))
            })
        }
        Expr::ProcessVersion => {
            let blk = ctx.block();
            let handle = blk.call(I64, "js_process_version", &[]);
            Ok(nanbox_string_inline(blk, &handle))
        }
        Expr::ObjectHasOwn(obj, key) => {
            rooting::with_operands_rooted(ctx, &[obj, key], |ctx, vals| {
                let obj_box = vals[0].clone();
                let key_box = vals[1].clone();
                Ok(ctx.block().call(
                    DOUBLE,
                    "js_object_has_own",
                    &[(DOUBLE, &obj_box), (DOUBLE, &key_box)],
                ))
            })
        }
        Expr::NumberIsNaN(operand) => {
            // Number.isNaN is strict: only returns true for actual
            // NaN values, NOT for NaN-tagged strings/pointers/bools.
            // The inline fcmp("uno",x,x) would return true for any
            // NaN-tagged value. Use the runtime which checks
            // is_number() first.
            let v = lower_expr(ctx, operand)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_number_is_nan", &[(DOUBLE, &v)]))
        }
        Expr::FsMkdirSync(p) => {
            // Phase H fs: call js_fs_mkdir_sync. Node's fs.mkdirSync
            // is void so we discard the i32 status.
            let path_box = lower_expr(ctx, p)?;
            let _ = ctx
                .block()
                .call(I32, "js_fs_mkdir_sync", &[(DOUBLE, &path_box)]);
            Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
        }
        Expr::IteratorToArray(o) => {
            // Walk the iterator protocol: call .next() in a loop, collect .value entries
            // into a fresh array. Runtime returns the raw ArrayHeader pointer, we re-NaN-box
            // so callers that expect an array-valued NaN-box work correctly.
            let iter_box = lower_expr(ctx, o)?;
            let blk = ctx.block();
            let arr_ptr = blk.call(I64, "js_iterator_to_array", &[(DOUBLE, &iter_box)]);
            Ok(nanbox_pointer_inline(blk, &arr_ptr))
        }
        Expr::GetIterator(o) => {
            let v = lower_expr(ctx, o)?;
            Ok(ctx.block().call(DOUBLE, "js_get_iterator", &[(DOUBLE, &v)]))
        }
        Expr::GetAsyncIterator(o) => {
            let v = lower_expr(ctx, o)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_get_async_iterator", &[(DOUBLE, &v)]))
        }
        Expr::ForOfToArray(o) => {
            // #321: materialize an untyped `for...of` receiver into a plain
            // Array. Runtime inspects the value's GC kind (Map → [k,v]
            // pairs, Set → values, Array → itself, string → chars, else
            // drive `[Symbol.iterator]`) and returns a NaN-boxed array
            // JSValue the index loop can read via `.length` / `arr[i]`.
            let v = lower_expr(ctx, o)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_for_of_to_array", &[(DOUBLE, &v)]))
        }
        Expr::ForAwaitToArray(o) => {
            let v = lower_expr(ctx, o)?;
            let undefined = double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
            Ok(ctx.block().call(
                DOUBLE,
                "js_array_from_async",
                &[(DOUBLE, &v), (DOUBLE, &undefined), (DOUBLE, &undefined)],
            ))
        }
        Expr::WeakRefDeref(o) => {
            // `ref.deref()` — returns the wrapped target (or undefined if
            // collected; GC never clears the stub slot, so always returns
            // the target). Runtime reads the `target` field from the WeakRef
            // wrapper object and returns its stored NaN-boxed value, so
            // downstream paths (`.length`, method dispatch) see the real
            // tagged pointer again.
            let v = lower_expr(ctx, o)?;
            Ok(ctx
                .block()
                .call(DOUBLE, "js_weakref_deref", &[(DOUBLE, &v)]))
        }
        // `new Uint8Array([1, 2, 3])` — materialize an Array<number>
        // and convert to a BufferHeader via js_buffer_from_array so
        // `TextDecoder.decode(new Uint8Array([...]))` works and
        // `encoder.encode(...)` result can be used interchangeably.
        Expr::Uint8ArrayNew(arg) => {
            // `new Uint8Array(arg)` has three forms:
            //   - `new Uint8Array()` → empty buffer (length 0)
            //   - `new Uint8Array(N)` where N is a number → zero-filled buffer of length N
            //   - `new Uint8Array([1, 2, 3])` → buffer initialized from array
            // The codegen detects the literal-number case at compile time and routes
            // it to `js_uint8array_alloc` so we don't read garbage from a
            // number-as-array while still preserving Uint8Array identity.
            // Other shapes flow through `js_uint8array_new`, which dispatches
            // between numeric lengths and source arrays at runtime.
            match arg.as_deref() {
                None => {
                    let blk = ctx.block();
                    let h = blk.call(I64, "js_uint8array_alloc", &[(I32, "0")]);
                    Ok(nanbox_pointer_inline(blk, &h))
                }
                // Only take the i32 fast path when the literal fits in an i32;
                // a larger length (`new Uint8Array(1e15)`) would truncate via
                // `*n as i32`, so fall through to the runtime f64 path which
                // throws `RangeError: Array buffer allocation failed` (#5067).
                Some(Expr::Integer(n)) if *n >= i32::MIN as i64 && *n <= i32::MAX as i64 => {
                    let size_str = (*n as i32).to_string();
                    let blk = ctx.block();
                    let h = blk.call(I64, "js_uint8array_alloc", &[(I32, &size_str)]);
                    Ok(nanbox_pointer_inline(blk, &h))
                }
                Some(Expr::Number(n))
                    if n.fract() == 0.0 && *n >= 0.0 && *n < (i32::MAX as f64) =>
                {
                    let size_str = (*n as i32).to_string();
                    let blk = ctx.block();
                    let h = blk.call(I64, "js_uint8array_alloc", &[(I32, &size_str)]);
                    Ok(nanbox_pointer_inline(blk, &h))
                }
                Some(e) => {
                    // Non-literal case: `new Uint8Array(x)` where x is a
                    // variable/expression. At codegen time we can't tell if
                    // x is a number (length) or an array (source data), so
                    // dispatch at runtime via `js_uint8array_new` which
                    // inspects the NaN-box tag. Prior to this fix the catch-
                    // all always called `js_uint8array_from_array`, which
                    // treated numeric lengths as ArrayHeader pointers and
                    // silently returned a zero-length buffer (closes #38).
                    let val_box = lower_expr(ctx, e)?;
                    let blk = ctx.block();
                    let buf_handle = blk.call(I64, "js_uint8array_new", &[(DOUBLE, &val_box)]);
                    Ok(nanbox_pointer_inline(blk, &buf_handle))
                }
            }
        }
        Expr::Uint8ArrayLength(arr) => {
            let v = lower_expr(ctx, arr)?;
            let blk = ctx.block();
            let handle = unbox_to_i64(blk, &v);
            let len_i32 = blk.call(I32, "js_buffer_length", &[(I64, &handle)]);
            let lowered = LoweredValue::buffer_len(len_i32);
            ctx.record_lowered_value(
                "Uint8ArrayLength",
                None,
                "Uint8ArrayLength.native_buffer_len",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(materialize_js_value(
                ctx,
                lowered,
                MaterializationReason::FunctionAbi,
            ))
        }
        Expr::Uint8ArrayGet {
            array,
            index,
            element_offset,
        } => {
            // A symbol-keyed read (`u8[Symbol.toStringTag]`,
            // `u8[Symbol.iterator]`) must resolve through the symbol-property
            // path, which exposes the `%TypedArray%.prototype` symbol accessors
            // (`@@toStringTag` — used by `safe-stable-stringify` — and
            // `@@iterator`). The dynamic-index helper below stringifies the key
            // and would miss them.
            if matches!(
                index.as_ref(),
                Expr::SymbolFor(_) | Expr::WellKnownSymbol(_)
            ) {
                // `Symbol.for(k)` interns — it allocates a SymbolHeader on
                // first use — so the receiver was live across an allocation.
                return rooting::with_operands_rooted(ctx, &[array, index], |ctx, vals| {
                    let a = vals[0].clone();
                    let key = vals[1].clone();
                    Ok(super::index_get::lower_symbol_property_get_ic(
                        ctx, &a, &key,
                    ))
                });
            }
            if let Some(value) =
                lower_buffer_load(ctx, array, index, BufferAccessSpec::uint8array_get())?
            {
                let reason = buffer_access_materialization_reason(ctx, array);
                return Ok(materialize_js_value(ctx, value, reason));
            }
            // A `TaPtr` parameter's entry-bound view: the same checked tier
            // `IndexGet` takes (expr/proven_view_access.rs), a bounds compare
            // against the hoisted length and a byte load. Local `Uint8Array`
            // views index by byte, so `proven_view_receiver` declines them.
            if let Some(value) = crate::try_lower!(
                ctx,
                super::try_lower_proven_view_checked_f64_load(ctx, array, index)
            )? {
                return Ok(value);
            }
            // All numeric byte cells use the same checked element read,
            // including an unknown/fractional key. Strong tracked views above
            // keep their native proof; misses keep the boxed [[Get]] protocol.
            if let Some(value) = crate::try_lower!(
                ctx,
                super::ta_element_read::try_lower(ctx, array, index, *element_offset, false)
            )? {
                return Ok(value);
            }
            if !numeric_index_has_integer_array_index_proof(ctx, index) {
                return rooting::with_operands_rooted(ctx, &[array, index], |ctx, vals| {
                    if let Some(access) = super::u8_buffer_read::byte_view_param_for(
                        ctx,
                        array,
                        &vals[0],
                        &super::u8_buffer_read::U8_BRANDS,
                        super::byte_cell::Owners::MaybeShared,
                    ) {
                        return Ok(super::index_get::inline_dyn_typed_array::lower_inline_dyn_typed_array_get_with_byte_view_param(
                            ctx, &vals[0], &vals[1], false, Some(&access),
                        ));
                    }
                    // A key without an integer-index proof (`lengthCosts[len]`
                    // with a double loop counter, `extra[tLen[i]]`) still reads
                    // inline: header test, Number key in [0, 2^32) and integral,
                    // live-length bounds, byte load. Misses take the complete
                    // `[[Get]]` (ta_element_read's exits).
                    Ok(super::ta_element_read::emit_get_any_key(
                        ctx, &vals[0], &vals[1], 1,
                    ))
                });
            }
            // #6088: a proven non-negative integer key whose value is NOT
            // proven in bounds (the inline load above bailed). The native i32
            // accessor returns the `0` byte-sentinel for an out-of-range read;
            // a JS-value `u8[i]` must instead read `undefined` (ECMAScript
            // IntegerIndexedExotic `[[Get]]`). In-range reads still return the
            // byte as a number.
            //
            // The receiver is lowered first (spec order: the MemberExpression's
            // base before its key) and was live across `lower_index_i32`, which
            // lowers arbitrary user code. See the module header for why the
            // index cannot simply join the operand list.
            rooting::with_operands_rooted_across(
                ctx,
                &[array],
                &[index],
                |ctx| lower_index_i32(ctx, index),
                |ctx, vals, idx_i32| {
                    Ok(super::u8_buffer_read::emit_u8_cached_get_value(
                        ctx,
                        array,
                        &vals[0],
                        &idx_i32,
                        "js_uint8array_index_get_value",
                    ))
                },
            )
        }
        Expr::BufferIndexGet {
            buffer,
            index,
            element_offset,
        } => {
            // Proven-bounds inline load keeps the native fast path.
            if let Some(value) =
                lower_buffer_load(ctx, buffer, index, BufferAccessSpec::buffer_index_get())?
            {
                let reason = buffer_access_materialization_reason(ctx, buffer);
                return Ok(materialize_js_value(ctx, value, reason));
            }
            if let Some(value) = crate::try_lower!(
                ctx,
                super::ta_element_read::try_lower(ctx, buffer, index, *element_offset, false)
            )? {
                return Ok(value);
            }
            // #6088: out-of-range → `undefined`, not the `0` byte-sentinel the
            // native `js_buffer_get` accessor is forced to return.
            //
            // Same shape as `Uint8ArrayGet`'s tail above: receiver live across
            // the caller-controlled index lowering.
            rooting::with_operands_rooted_across(
                ctx,
                &[buffer],
                &[index],
                |ctx| lower_index_i32(ctx, index),
                |ctx, vals, idx_i32| {
                    Ok(super::u8_buffer_read::emit_u8_cached_get_value(
                        ctx,
                        buffer,
                        &vals[0],
                        &idx_i32,
                        "js_buffer_index_get_value",
                    ))
                },
            )
        }
        Expr::Uint8ArraySet {
            array,
            index,
            value,
            element_offset,
        } => {
            if let Some(store) =
                lower_buffer_store(ctx, array, index, value, BufferAccessSpec::uint8array_set())?
            {
                if value_discarded {
                    return Ok(double_literal(0.0));
                }
                return Ok(materialize_js_value(
                    ctx,
                    store.result,
                    MaterializationReason::FunctionAbi,
                ));
            }
            // A `TaPtr` parameter's entry-bound view: the same checked store
            // `IndexSet` takes (expr/proven_view_access.rs) — a bounds compare
            // against the hoisted length and one byte store, with no per-store
            // receiver guard. That tier keeps ToUint8 with the guarded path
            // below unless the value is a proven exact-i32 (its truncated low
            // byte IS ToUint8 there), and an out-of-range index stays the
            // silent no-op the spec requires.
            if let Some(stored) = crate::try_lower!(
                ctx,
                super::try_lower_proven_view_checked_store(ctx, array, index, value)
            )? {
                if value_discarded {
                    return Ok(double_literal(0.0));
                }
                return Ok(materialize_js_value(
                    ctx,
                    stored,
                    MaterializationReason::FunctionAbi,
                ));
            }
            // R-TA-SITE-DECL: a site the facts prove an owner of one kind
            // takes the single proven store (expr/typed_element.rs).
            if super::typed_element::taken_site_kind(ctx, *element_offset).is_some() {
                let strict = ctx.is_strict_fn;
                if let Some(stored) = super::typed_element::try_lower_store(
                    ctx,
                    array,
                    index,
                    value,
                    *element_offset,
                    strict,
                    value_discarded,
                )? {
                    if value_discarded {
                        return Ok(double_literal(0.0));
                    }
                    return Ok(stored);
                }
            }
            // A byte declaration alone does not prove the receiver: an
            // unproven one keeps the guarded store below, but its misses take
            // the complete dynamic `[[Set]]` with the boxed receiver.
            let proven = super::ta_element_read::byte_receiver_is_proven(ctx, array);
            // A value that needs ToNumber (an object, a string, a Boolean, a
            // BigInt, ...) takes the runtime's element store with the JS
            // value: it converts before its bounds test (the conversion can
            // run program code, throw, detach or shrink the view) and the
            // assignment's result is the value itself.
            if !numeric_index_has_integer_array_index_proof(ctx, index)
                || super::byte_store_value_needs_tonumber(ctx, value)
            {
                if !proven {
                    return super::index_set_typed_array::lower_dynamic_byte_store(
                        ctx,
                        array,
                        index,
                        value,
                        ctx.is_strict_fn,
                    );
                }
                // A non-numeric key uses ordinary [[Set]] semantics (including
                // typed-array named expandos and Symbol keys). The numeric-only
                // polymorphic index helper can handle byte indices, but its
                // typed-array arm treats a computed string as an invalid element
                // index and silently drops it (`u8["p" + k] = v`).
                let key_maybe_string = !is_numeric_expr(ctx, index);
                // Receiver live across BOTH the key's and the value's lowering,
                // key live across the value's — the `m.set(k, v)` shape
                // `RootedOperands::push` documents.
                let result =
                    rooting::with_operands_rooted(ctx, &[array, index, value], |ctx, vals| {
                        let a = vals[0].clone();
                        let key = vals[1].clone();
                        let val = vals[2].clone();
                        let strict = if ctx.is_strict_fn { "1" } else { "0" };
                        // The proofs above are static. An unproven key or value
                        // (`u8[p++] = c` with `p` from a `number` parameter, which
                        // could hold a BigInt) is still, at run time, usually a
                        // plain Number index into a Uint8Array: the header-guarded
                        // byte store tests exactly that, and a plain-Number value
                        // has no conversion to order before the bounds test. Every
                        // miss takes the complete runtime store below.
                        if ctx.block().is_terminated() {
                            // An operand threw: no block may branch on its
                            // dropped values (#11450).
                            return Ok(val);
                        }
                        // Both runtime stores return the right-hand side they
                        // kept across program code, the assignment's value.
                        Ok(super::u8_buffer_read::emit_u8_cached_dyn_set(
                            ctx,
                            &a,
                            &key,
                            &val,
                            |ctx| {
                                let blk = ctx.block();
                                if key_maybe_string {
                                    // `Uint8ArraySet` is an assignment expression: use
                                    // the canonical receiver-aware setter so expando
                                    // keys, numeric-looking runtime strings, Symbols
                                    // and strictness all match ordinary JavaScript
                                    // property assignment.
                                    blk.call(
                                        DOUBLE,
                                        "js_put_value_set",
                                        &[
                                            (DOUBLE, &a),
                                            (DOUBLE, &key),
                                            (DOUBLE, &val),
                                            (DOUBLE, &a),
                                            (I32, strict),
                                        ],
                                    )
                                } else {
                                    let handle = unbox_to_i64(blk, &a);
                                    blk.call(
                                        DOUBLE,
                                        "js_typed_array_index_set_dynamic",
                                        &[(I64, &handle), (DOUBLE, &key), (DOUBLE, &val)],
                                    )
                                }
                            },
                        ))
                    })?;
                if value_discarded {
                    return Ok(double_literal(0.0));
                }
                return Ok(result);
            }

            let idx_is_i32 = can_lower_expr_as_i32(
                index,
                &ctx.i32_counter_slots,
                ctx.flat_const_arrays,
                &ctx.array_row_aliases,
                ctx.integer_locals,
                &ctx.const_number_locals,
                ctx.clamp3_functions,
                ctx.clamp_u8_functions,
                ctx.integer_returning_functions,
                ctx.i32_identity_functions,
                ctx.unsigned_i32_locals,
            );
            let val_is_i32 = can_lower_expr_as_i32(
                value,
                &ctx.i32_counter_slots,
                ctx.flat_const_arrays,
                &ctx.array_row_aliases,
                ctx.integer_locals,
                &ctx.const_number_locals,
                ctx.clamp3_functions,
                ctx.clamp_u8_functions,
                ctx.integer_returning_functions,
                ctx.i32_identity_functions,
                ctx.unsigned_i32_locals,
            );
            // `idx_d` / `val_d`: the key and value as Numbers, for an
            // unproven receiver's dynamic miss.
            let (idx_i32, idx_d) = if idx_is_i32 {
                let i32v = lower_expr_as_i32(ctx, index)?;
                let d = (!proven).then(|| ctx.block().sitofp(I32, &i32v, DOUBLE));
                (i32v, d)
            } else {
                let i = lower_expr(ctx, index)?;
                (ctx.block().fptosi(DOUBLE, &i, I32), Some(i))
            };
            // `raw_value`: the assignment's result when the value is no exact
            // int32 (`(u8[i] = 1.5)` is 1.5, not the stored 1).
            let mut raw_value = None;
            // A used result is the right-hand side itself, not the byte's
            // chain (ECMA-262 13.15.2): the chain gives only ToInt32 of it.
            let val_is_i32 = val_is_i32
                && (value_discarded || super::misc_methods::chain_value_is_int32(ctx, value));
            let (val_i32, val_d) = if val_is_i32 {
                let i32v = lower_expr_as_i32(ctx, value)?;
                let d = (!proven).then(|| ctx.block().sitofp(I32, &i32v, DOUBLE));
                (i32v, d)
            } else {
                // A byte store is ToInt32 mod 2^8. A bare `fptosi -> i32` is
                // poison outside int32 range (x86 yields 0x80000000), so
                // storing 4294967295 wrote 0 instead of 255.
                let v = lower_expr(ctx, value)?;
                let wrapped = ctx.toint32_wrap(&v);
                if super::byte_store_tonumber_on() {
                    raw_value = Some(v.clone());
                }
                (wrapped, Some(v))
            };
            let strict = ctx.is_strict_fn;
            // A heap value took the runtime store above: the miss arm's
            // result needs no re-read.
            debug_assert!(!super::byte_store_value_needs_tonumber(ctx, value));
            let miss = |helper| match (proven, idx_d.as_deref(), val_d.as_deref()) {
                (false, Some(idx_d), Some(val_d)) => super::u8_buffer_read::ByteSetMiss::Dynamic {
                    idx_d,
                    val_d,
                    strict,
                },
                _ => super::u8_buffer_read::ByteSetMiss::Helper(helper),
            };
            // Slow path accepts either BufferHeader-backed Uint8Arrays or
            // NativeArena typed views.
            let a = lower_expr(ctx, array)?;
            // #10515: admitted owning byte views store inline.
            let miss = miss("js_uint8array_set");
            super::u8_buffer_read::emit_u8_cached_set_i32(ctx, array, &a, &idx_i32, &val_i32, miss);
            let reason = buffer_access_materialization_reason(ctx, array);
            let slow = LoweredValue {
                semantic: SemanticKind::JsNumber,
                rep: NativeRep::I32,
                llvm_ty: I32,
                value: val_i32.clone(),
            };
            ctx.record_lowered_value_with_access_mode(
                "Uint8ArraySet",
                None,
                "Uint8ArraySet.slow_path",
                &slow,
                Some(BoundsState::Unknown),
                None,
                Some(BufferAccessMode::DynamicFallback),
                Some(reason.clone()),
                false,
                false,
                Vec::new(),
            );
            if value_discarded {
                return Ok(double_literal(0.0));
            }
            if let Some(v) = raw_value {
                return Ok(v);
            }
            Ok(materialize_js_value(ctx, slow, reason))
        }
        Expr::BufferIndexSet {
            buffer,
            index,
            value,
            element_offset,
        } => {
            if let Some(store) = lower_buffer_store(
                ctx,
                buffer,
                index,
                value,
                BufferAccessSpec::buffer_index_set(),
            )? {
                if value_discarded {
                    return Ok(double_literal(0.0));
                }
                return Ok(materialize_js_value(
                    ctx,
                    store.result,
                    MaterializationReason::FunctionAbi,
                ));
            }
            // R-TA-SITE-DECL, as `Uint8ArraySet`.
            if super::typed_element::taken_site_kind(ctx, *element_offset).is_some() {
                let strict = ctx.is_strict_fn;
                if let Some(stored) = super::typed_element::try_lower_store(
                    ctx,
                    buffer,
                    index,
                    value,
                    *element_offset,
                    strict,
                    value_discarded,
                )? {
                    if value_discarded {
                        return Ok(double_literal(0.0));
                    }
                    return Ok(stored);
                }
            }
            // The same rule as `Uint8ArraySet`: an unproven receiver keeps the
            // guarded store, its misses the complete dynamic `[[Set]]`. Its
            // i32 key must then be the exact index: `fptosi` of another Number
            // would hit a byte the dynamic `[[Set]]` never writes.
            let proven = super::ta_element_read::byte_receiver_is_proven(ctx, buffer);
            // The receiver proof says nothing about a named key. Retain
            // the boxed key and RHS for OrdinarySet on a proven Buffer too.
            if !numeric_index_has_integer_array_index_proof(ctx, index)
                && (!proven || !super::ta_element_read::key_is_number(ctx, index))
            {
                return super::index_set_typed_array::lower_dynamic_byte_store(
                    ctx,
                    buffer,
                    index,
                    value,
                    ctx.is_strict_fn,
                );
            }
            // The same rule as `Uint8ArraySet`: a value that needs ToNumber
            // takes the runtime's complete `[[Set]]` with the JS value.
            if super::byte_store_value_needs_tonumber(ctx, value) {
                let strict = if ctx.is_strict_fn { "1" } else { "0" };
                let result =
                    rooting::with_operands_rooted(ctx, &[buffer, index, value], |ctx, vals| {
                        Ok(ctx.block().call(
                            DOUBLE,
                            "js_dyn_index_set_strict",
                            &[
                                (DOUBLE, &vals[0]),
                                (DOUBLE, &vals[1]),
                                (DOUBLE, &vals[2]),
                                (I32, strict),
                            ],
                        ))
                    })?;
                if value_discarded {
                    return Ok(double_literal(0.0));
                }
                return Ok(result);
            }

            let idx_is_i32 = can_lower_expr_as_i32(
                index,
                &ctx.i32_counter_slots,
                ctx.flat_const_arrays,
                &ctx.array_row_aliases,
                ctx.integer_locals,
                &ctx.const_number_locals,
                ctx.clamp3_functions,
                ctx.clamp_u8_functions,
                ctx.integer_returning_functions,
                ctx.i32_identity_functions,
                ctx.unsigned_i32_locals,
            );
            let val_is_i32 = can_lower_expr_as_i32(
                value,
                &ctx.i32_counter_slots,
                ctx.flat_const_arrays,
                &ctx.array_row_aliases,
                ctx.integer_locals,
                &ctx.const_number_locals,
                ctx.clamp3_functions,
                ctx.clamp_u8_functions,
                ctx.integer_returning_functions,
                ctx.i32_identity_functions,
                ctx.unsigned_i32_locals,
            );
            // `idx_d` / `val_d`: the key and value as Numbers, for an
            // unproven receiver's dynamic miss.
            let (idx_i32, idx_d) = if idx_is_i32 {
                let i32v = lower_expr_as_i32(ctx, index)?;
                let d = (!proven).then(|| ctx.block().sitofp(I32, &i32v, DOUBLE));
                (i32v, d)
            } else {
                let i = lower_expr(ctx, index)?;
                (ctx.block().fptosi(DOUBLE, &i, I32), Some(i))
            };
            // `raw_value`: the assignment's result when the value is no exact
            // int32 (`(u8[i] = 1.5)` is 1.5, not the stored 1).
            let mut raw_value = None;
            // A used result is the right-hand side itself, not the byte's
            // chain (ECMA-262 13.15.2): the chain gives only ToInt32 of it.
            let val_is_i32 = val_is_i32
                && (value_discarded || super::misc_methods::chain_value_is_int32(ctx, value));
            let (val_i32, val_d) = if val_is_i32 {
                let i32v = lower_expr_as_i32(ctx, value)?;
                let d = (!proven).then(|| ctx.block().sitofp(I32, &i32v, DOUBLE));
                (i32v, d)
            } else {
                // A byte store is ToInt32 mod 2^8. A bare `fptosi -> i32` is
                // poison outside int32 range (x86 yields 0x80000000), so
                // storing 4294967295 wrote 0 instead of 255.
                let v = lower_expr(ctx, value)?;
                let wrapped = ctx.toint32_wrap(&v);
                if super::byte_store_tonumber_on() {
                    raw_value = Some(v.clone());
                }
                (wrapped, Some(v))
            };
            let strict = ctx.is_strict_fn;
            // A heap value took the runtime store above: the miss arm's
            // result needs no re-read.
            debug_assert!(!super::byte_store_value_needs_tonumber(ctx, value));
            let miss = |helper| match (proven, idx_d.as_deref(), val_d.as_deref()) {
                (false, Some(idx_d), Some(val_d)) => super::u8_buffer_read::ByteSetMiss::Dynamic {
                    idx_d,
                    val_d,
                    strict,
                },
                _ => super::u8_buffer_read::ByteSetMiss::Helper(helper),
            };
            let a = lower_expr(ctx, buffer)?;
            let miss = miss("js_buffer_set");
            super::u8_buffer_read::emit_u8_cached_set_i32(
                ctx, buffer, &a, &idx_i32, &val_i32, miss,
            );
            let reason = buffer_access_materialization_reason(ctx, buffer);
            let slow = LoweredValue {
                semantic: SemanticKind::JsNumber,
                rep: NativeRep::I32,
                llvm_ty: I32,
                value: val_i32.clone(),
            };
            ctx.record_lowered_value_with_access_mode(
                "BufferIndexSet",
                None,
                "BufferIndexSet.slow_path",
                &slow,
                Some(BoundsState::Unknown),
                None,
                Some(BufferAccessMode::DynamicFallback),
                Some(reason.clone()),
                false,
                false,
                Vec::new(),
            );
            if value_discarded {
                return Ok(double_literal(0.0));
            }
            if let Some(v) = raw_value {
                return Ok(v);
            }
            Ok(materialize_js_value(ctx, slow, reason))
        }

        // `new Int32Array([1,2,3])` etc. — generic typed array constructor.
        // Routes through `js_typed_array_new_empty(kind, length)` for
        // compile-time-constant numeric lengths, or `js_typed_array_new(kind, val)`
        // for runtime-dispatched arguments (which inspects the NaN-box tag to
        // distinguish a numeric length from a source-array pointer).
        // Result is a normal POINTER_TAG JS value. Element/property fast paths
        // mask off the tag before reading the typed array's header, and runtime
        // consumers such as Atomics require the value to satisfy is_pointer().
        Expr::TypedArrayNew { kind, arg } => {
            let kind_str = (*kind as i32).to_string();
            match arg {
                None => {
                    let zero = "0".to_string();
                    let p = ctx.block().call(
                        I64,
                        "js_typed_array_new_empty",
                        &[(I32, &kind_str), (I32, &zero)],
                    );
                    Ok(nanbox_pointer_inline(ctx.block(), &p))
                }
                Some(arg_expr) => match arg_expr.as_ref() {
                    // Literal integer length: `new Int32Array(3)`. A negative
                    // literal (`new Int32Array(-1)`) is passed through verbatim
                    // so the runtime throws the spec RangeError (#3662).
                    // Only take the i32 fast path when the literal actually fits
                    // in an i32 — otherwise `*n as i32` would silently truncate
                    // a huge length (`new Uint8Array(1e15)` → a bogus -1.5e9),
                    // so fall through to the f64 runtime path which throws the
                    // proper `RangeError: Array buffer allocation failed` (#5067).
                    Expr::Integer(n) if *n >= i32::MIN as i64 && *n <= i32::MAX as i64 => {
                        let len_str = (*n as i32).to_string();
                        let p = ctx.block().call(
                            I64,
                            "js_typed_array_new_empty",
                            &[(I32, &kind_str), (I32, &len_str)],
                        );
                        Ok(nanbox_pointer_inline(ctx.block(), &p))
                    }
                    // Literal float that is a non-negative integer: `new Int32Array(3.0)`.
                    Expr::Number(f) if f.fract() == 0.0 && *f >= 0.0 && *f < (i32::MAX as f64) => {
                        let len_str = (*f as i32).to_string();
                        let p = ctx.block().call(
                            I64,
                            "js_typed_array_new_empty",
                            &[(I32, &kind_str), (I32, &len_str)],
                        );
                        Ok(nanbox_pointer_inline(ctx.block(), &p))
                    }
                    // Non-literal: dispatch at runtime based on the NaN-box tag.
                    // `js_typed_array_new` detects POINTER_TAG → copy from array,
                    // INT32_TAG / plain double → use as length.
                    _ => {
                        let val_box = lower_expr(ctx, arg_expr)?;
                        let blk = ctx.block();
                        let p = blk.call(
                            I64,
                            "js_typed_array_new",
                            &[(I32, &kind_str), (DOUBLE, &val_box)],
                        );
                        Ok(nanbox_pointer_inline(blk, &p))
                    }
                },
            }
        }

        Expr::NativeArenaAlloc(byte_length) => {
            let byte_length = lower_expr(ctx, byte_length)?;
            let byte_length_i64 = ctx.block().fptosi(DOUBLE, &byte_length, I64);
            let owner = ctx
                .block()
                .call(I64, "js_native_arena_alloc", &[(I64, &byte_length_i64)]);
            Ok(nanbox_pointer_inline(ctx.block(), &owner))
        }

        Expr::NativeArenaView {
            owner,
            kind,
            byte_offset,
            length,
        } => {
            let kind = *kind;
            rooting::with_operands_rooted(ctx, &[owner, byte_offset, length], |ctx, vals| {
                let owner_value = vals[0].clone();
                let byte_offset = vals[1].clone();
                let length = vals[2].clone();
                let blk = ctx.block();
                let owner_handle = unbox_to_i64(blk, &owner_value);
                let kind_i32 = (kind as i32).to_string();
                let byte_offset_i64 = blk.fptosi(DOUBLE, &byte_offset, I64);
                let length_i64 = blk.fptosi(DOUBLE, &length, I64);
                let view = blk.call(
                    I64,
                    "js_native_arena_view",
                    &[
                        (I64, &owner_handle),
                        (I32, &kind_i32),
                        (I64, &byte_offset_i64),
                        (I64, &length_i64),
                    ],
                );
                Ok(nanbox_pointer_inline(blk, &view))
            })
        }

        Expr::NativePodView {
            owner,
            byte_offset,
            count,
            view_type,
        } => lower_native_pod_view(ctx, owner, byte_offset, count, None, view_type.as_ref()),

        Expr::NativeArenaDispose(owner) => {
            let owner_value = lower_expr(ctx, owner)?;
            let blk = ctx.block();
            let owner_handle = unbox_to_i64(blk, &owner_value);
            blk.call_void("js_native_arena_dispose", &[(I64, &owner_handle)]);
            super::invalidate_native_owned_views_for_dispose(ctx, owner);
            Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
        }

        // -------- arr.unshift(value) --------
        // Issue #656: returns the new length per ECMA-262, not the (possibly
        // reallocated) array pointer. The runtime helper returns the new
        // header pointer for writeback purposes; we still need that to
        // update the local/capture/global slot, but the call's *value* is
        // the array length read from the new header.
        Expr::ArrayUnshift { array_id, value } => {
            let rooted_temp_1 = Expr::LocalGet(*array_id);
            let rooted_operands: [&perry_hir::Expr; 2] = [value, &rooted_temp_1];
            let (rooted_values, rooted_group) =
                crate::lower_call::lower_operand_list_rooted(ctx, &rooted_operands)?;
            let v = rooted_values[0].clone();
            let arr_box = rooted_values[1].clone();
            let blk = ctx.block();
            let arr_handle = unbox_to_i64(blk, &arr_box);
            let new_handle = blk.call(
                I64,
                "js_array_unshift_f64",
                &[(I64, &arr_handle), (DOUBLE, &v)],
            );
            let new_box = nanbox_pointer_inline(blk, &new_handle);
            // Write back the (possibly reallocated) head to the receiver's
            // storage. #6229: a boxed var goes through the shared boxed-aware writeback, since its
            // slot holds a box pointer, not the array.
            crate::lower_array_method::emit_grow_mutator_writeback(ctx, *array_id, &new_box)?;
            let len_i32 = crate::expr::array_length::emit_array_length_i32(ctx, &new_handle);
            let len_f64 = ctx.block().uitofp(I32, &len_i32, DOUBLE);
            let rooted_result = len_f64;
            rooted_group.release(ctx);
            Ok(rooted_result)
        }

        // -------- arr.entries() / .keys() / .values() --------
        // #2384: build a real `.next()`-bearing iterator OBJECT (not an eager
        // materialized array) so `const e = arr.entries(); e.next().value`
        // matches Node. Spread / for-of / Array.from already detect the
        // iterator class id (`js_array_clone`, `js_for_of_to_array`) and drive
        // `.next()`, so those paths keep working.
        Expr::ArrayEntries(arr) => {
            let arr_box = lower_expr(ctx, arr)?;
            let blk = ctx.block();
            // Full bits, not the 48-bit mask: the runtime router classifies
            // non-pointer receivers (Web Streams handle ids are plain
            // doubles whose masked bits look like heap addresses).
            let arr_handle = blk.bitcast_double_to_i64(&arr_box);
            let result = blk.call(I64, "js_array_entries_iter_obj", &[(I64, &arr_handle)]);
            Ok(nanbox_pointer_inline(blk, &result))
        }
        Expr::ArrayKeys(arr) => {
            let arr_box = lower_expr(ctx, arr)?;
            let blk = ctx.block();
            let arr_handle = blk.bitcast_double_to_i64(&arr_box);
            let result = blk.call(I64, "js_array_keys_iter_obj", &[(I64, &arr_handle)]);
            Ok(nanbox_pointer_inline(blk, &result))
        }
        Expr::ArrayValues(arr) => {
            let arr_box = lower_expr(ctx, arr)?;
            let blk = ctx.block();
            let arr_handle = blk.bitcast_double_to_i64(&arr_box);
            let result = blk.call(I64, "js_array_values_iter_obj", &[(I64, &arr_handle)]);
            Ok(nanbox_pointer_inline(blk, &result))
        }

        // -------- ClassRef --------
        // Fetch the class's constructor function object. Its own properties
        // provide the static symbols used by drizzle's `is(value, type)`.
        // Falls back to `0.0` when the class isn't in
        // class_ids (legacy callers checking truthiness). Refs #420.
        Expr::ClassRef(name) => {
            if let Some(&cid) = ctx.class_ids.get(name) {
                Ok(super::emit_class_value_cached(ctx, cid))
            } else {
                Ok(double_literal(0.0))
            }
        }

        // -------- CallSpread: function call with spread arguments --------
        // The common shape is `fn(...args)` — single spread, no regular
        // args, callee is a known FuncRef whose declared param count we
        // can read. Lower the spread source as an array, then extract
        // expected_count elements via `js_array_get_f64` and call the
        // function with the unpacked args.
        //
        // For unsupported shapes (multiple spread args, mixed regular
        // + spread, non-FuncRef callees, unknown signature) we fall
        // through to the previous stub behavior so the program at
        // least compiles. Those cases need their own follow-up.
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}

#[cfg(test)]
#[path = "uint8array_set_tonumber_tests.rs"]
mod uint8array_set_tonumber_tests;

#[cfg(test)]
#[path = "byte_read_miss_tests.rs"]
mod byte_read_miss_tests;

#[cfg(test)]
mod map_header_layout_tests {
    /// The offset the runtime pins with `offset_of!(MapHeader, used) == N`.
    fn runtime_map_used_offset() -> usize {
        let src = include_str!("../../../perry-runtime/src/map.rs");
        let needle = "offset_of!(MapHeader, used) == ";
        let rest = src
            .split_once(needle)
            .expect("MapHeader::used offset assertion not found in map.rs - was it renamed?")
            .1;
        let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
        digits.parse().expect("offset is a decimal literal")
    }

    #[test]
    fn map_header_used_offset_is_what_codegen_assumes() {
        assert_eq!(
            super::MAP_HEADER_USED_OFFSET.parse::<usize>().unwrap(),
            runtime_map_used_offset(),
            "codegen emits a stale MapHeader::used offset; the tombstone lane \
             would read the wrong header word and mis-admit holey maps",
        );
    }
}
