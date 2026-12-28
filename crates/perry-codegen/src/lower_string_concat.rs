//! String CONCATENATION and self-append lowering.
//!
//! Split out of `lower_string_method.rs` (#7615 slice 8). That file was 1,957
//! lines against `scripts/check_file_size.sh`'s 2,000-line cap, and the Layer 1
//! rooting migration has to add closure scopes to five of the functions here —
//! `with_operands_rooted` and `with_rooted_accumulator` both re-indent the body
//! they own, which is line growth on a file with 43 lines of headroom.
//!
//! Pure move, no behaviour change. The boundary is the one the file already
//! had: everything above it dispatches a `str.<method>(...)` call, everything
//! here lowers `a + b` / `s += x` on strings. `str_operand_handle_tag_dispatched`
//! is `pub(crate)` rather than private because three of the dispatch arms above
//! call it.

use anyhow::{Result, anyhow};
use perry_hir::Expr;

use crate::expr::{
    FnCtx, current_closure_ptr_value, emit_root_nanbox_store_on_block, lower_expr,
    nanbox_string_inline, operand_keeps_string, unbox_str_handle,
};
use crate::type_analysis::{is_string_claim, is_string_expr, string_value_is_runtime_guaranteed};
use crate::types::{DOUBLE, I1, I32, I64};

use crate::rooting::{
    EmittedValue, Repr, RootedGroup, operand_may_collect, with_operands_rooted, with_rooted_group,
};

/// Storage used by a source-level binding that can own an appendable string.
///
/// Heap cells and module roots are variable storage, not aliases of the value
/// they contain. Keeping that distinction here lets them retain the unique
/// string bit until an ordinary `LocalGet` extracts the value (#8432).
enum StringAppendTarget {
    /// A binding in a scope context object (`crate::scope_env`).
    Scoped(u32),
    LocalSlot(String),
    BoxedLocal(String),
    Captured {
        id: u32,
        index: u32,
        boxed: bool,
    },
    ModuleGlobal(String),
}

impl StringAppendTarget {
    fn for_local(ctx: &FnCtx<'_>, local_id: u32) -> Option<Self> {
        if ctx.boxed_vars.contains(&local_id)
            && crate::scope_env::access::slot(ctx, local_id).is_some()
            && (ctx.closure_captures.contains_key(&local_id) || ctx.locals.contains_key(&local_id))
        {
            return Some(Self::Scoped(local_id));
        }
        if let Some(&index) = ctx.closure_captures.get(&local_id) {
            return Some(Self::Captured {
                id: local_id,
                index,
                boxed: ctx.boxed_vars.contains(&local_id),
            });
        }
        if ctx.boxed_vars.contains(&local_id) && !ctx.module_globals.contains_key(&local_id) {
            return ctx.locals.get(&local_id).cloned().map(Self::BoxedLocal);
        }
        if let Some(slot) = ctx.locals.get(&local_id).cloned() {
            return Some(Self::LocalSlot(slot));
        }
        ctx.module_globals
            .get(&local_id)
            .map(|name| Self::ModuleGlobal(format!("@{name}")))
    }

    fn load(&self, ctx: &mut FnCtx<'_>) -> Result<String> {
        match self {
            Self::LocalSlot(slot) | Self::ModuleGlobal(slot) => Ok(ctx.block().load(DOUBLE, slot)),
            Self::Scoped(id) => {
                let bits = crate::scope_env::access::read_scoped(ctx, *id)?
                    .expect("scoped binding has a base here");
                Ok(ctx.block().bitcast_i64_to_double(&bits))
            }
            Self::BoxedLocal(box_slot) => {
                let blk = ctx.block();
                let box_ptr = blk.load(I64, box_slot);
                let bits = blk.call(I64, "js_box_get_bits", &[(I64, &box_ptr)]);
                Ok(blk.bitcast_i64_to_double(&bits))
            }
            Self::Captured { id, index, boxed } => {
                if *boxed {
                    let cell = crate::expr::load_boxed_local_pointer(ctx, *id)?
                        .expect("boxed capture has a cell here");
                    let bits = ctx.block().call(I64, "js_box_get_bits", &[(I64, &cell)]);
                    return Ok(ctx.block().bitcast_i64_to_double(&bits));
                }
                let closure_ptr =
                    current_closure_ptr_value(ctx, "captured string self-append load")?;
                let index = index.to_string();
                let bits = ctx.block().call(
                    I64,
                    "js_closure_get_capture_bits",
                    &[(I64, &closure_ptr), (I32, &index)],
                );
                Ok(ctx.block().bitcast_i64_to_double(&bits))
            }
        }
    }

    fn store(&self, ctx: &mut FnCtx<'_>, value: &str) -> Result<()> {
        match self {
            Self::LocalSlot(slot) => ctx.block().store(DOUBLE, value, slot),
            Self::ModuleGlobal(slot) => emit_root_nanbox_store_on_block(ctx.block(), value, slot),
            Self::Scoped(id) => {
                // The rhs and append helper can collect: the base is loaded
                // fresh here.
                let value_bits = ctx.block().bitcast_double_to_i64(value);
                crate::scope_env::access::write_scoped(ctx, *id, &value_bits)?;
            }
            Self::BoxedLocal(box_slot) => {
                let blk = ctx.block();
                let box_ptr = blk.load(I64, box_slot);
                let value_bits = blk.bitcast_double_to_i64(value);
                blk.call_void("js_box_set_bits", &[(I64, &box_ptr), (I64, &value_bits)]);
                // js_box_set_bits owns the precise cell barrier.
            }
            Self::Captured { id, index, boxed } => {
                // Reload through the same cell-owner accessor used by ordinary
                // boxed reads/writes; the rhs and append helper can collect.
                if *boxed {
                    let cell = crate::expr::load_boxed_local_pointer(ctx, *id)?
                        .expect("boxed capture has a cell here");
                    let value_bits = ctx.block().bitcast_double_to_i64(value);
                    ctx.block()
                        .call_void("js_box_set_bits", &[(I64, &cell), (I64, &value_bits)]);
                    // js_box_set_bits owns the precise cell barrier.
                } else {
                    let closure_ptr =
                        current_closure_ptr_value(ctx, "captured string self-append store")?;
                    let index = index.to_string();
                    let value_bits = ctx.block().bitcast_double_to_i64(value);
                    ctx.block().call_void(
                        "js_closure_set_capture_bits",
                        &[(I64, &closure_ptr), (I32, &index), (I64, &value_bits)],
                    );
                    // The runtime capture setter owns the precise slot barrier.
                }
            }
        }
        Ok(())
    }
}

/// Whether `local_id` has storage that can be read-modify-written by the
/// amortized string append lowering.
pub(crate) fn can_lower_string_self_append(ctx: &FnCtx<'_>, local_id: u32) -> bool {
    StringAppendTarget::for_local(ctx, local_id).is_some()
}

/// Lower the `str = str + rhs` self-append pattern. Uses the in-place
/// `js_string_append` runtime function (refcount=1 → mutate in place,
/// otherwise allocate). The returned pointer is stored back to the binding's
/// slot/cell/root — `js_string_append` may realloc when growing past capacity.
///
/// This is the load-bearing optimization for the canonical `let str = "";
/// for (...) str = str + "a"` string-build pattern.
pub(crate) fn lower_string_self_append(
    ctx: &mut FnCtx<'_>,
    local_id: u32,
    rhs: &Expr,
) -> Result<String> {
    let target = StringAppendTarget::for_local(ctx, local_id)
        .ok_or_else(|| anyhow!("string self-append: local {} not in scope", local_id))?;

    // A declared string type is permission to select this lowering, not proof
    // that the slot contains a string. Use the same inline tag dispatch for
    // canonical and ordinary boxed locals: this keeps the true-string append
    // arm direct and makes the annotation-lie arm choose the real JS `+`.
    lower_tag_dispatched_str_self_append(ctx, local_id, rhs, &target)
}

/// The length of the heap string in `value`; 0 for any other value.
fn heap_string_length(ctx: &mut FnCtx<'_>, value: &str) -> String {
    use crate::nanbox::{POINTER_MASK_I64, STRING_TAG_TOP16_I64};
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(value);
    let tag = blk.lshr(I64, &bits, "48");
    // Emitted inline for speed; `value/string_word.rs` is the runtime's copy.
    let is_heap = blk.icmp_eq(I64, &tag, STRING_TAG_TOP16_I64);
    let handle = blk.and(I64, &bits, POINTER_MASK_I64);
    let handle = blk.select(I1, &is_heap, I64, &handle, "0");
    blk.safe_load_i32_from_ptr(&handle)
}

/// The length of `lhs`, the left side of `s += rhs`, when a part of `rhs` that
/// `may_run_code` can append to `s` too: `s += (s += "b")`, `s += f()`. That
/// append grows the string in place, so `lhs` would no longer be the value `s`
/// had before `rhs`.
fn length_before_rhs(
    ctx: &mut FnCtx<'_>,
    id: u32,
    lhs: &str,
    rhs: &[&Expr],
    may_run_code: fn(&FnCtx<'_>, &Expr) -> bool,
) -> Option<String> {
    let may_grow = rhs
        .iter()
        .any(|part| may_run_code(ctx, part) && !operand_keeps_string(ctx, part, id));
    may_grow.then(|| heap_string_length(ctx, lhs))
}

/// The root of the left side as it was before `rhs`: a string that is longer
/// than `length` ([`length_before_rhs`]) by now is cut back to it, in a copy.
fn cut_to_length_before_rhs(
    ctx: &mut FnCtx<'_>,
    group: &mut RootedGroup<'_>,
    lhs_root: EmittedValue,
    length: &str,
) -> EmittedValue {
    let lhs = group.reread_emitted(ctx, lhs_root);
    let length_now = heap_string_length(ctx, &lhs);
    let grown = ctx.block().icmp_ne(I32, &length_now, length);
    let kept_pred = ctx.block().label.clone();
    let cut_idx = ctx.new_cold_block("strapp.cut");
    let done_idx = ctx.new_block("strapp.uncut");
    let cut_label = ctx.block_label(cut_idx);
    let done_label = ctx.block_label(done_idx);
    ctx.block().cond_br(&grown, &cut_label, &done_label);

    ctx.current_block = cut_idx;
    let bits = ctx.block().bitcast_double_to_i64(&lhs);
    let handle = ctx.block().and(I64, &bits, crate::nanbox::POINTER_MASK_I64);
    let prefix = ctx.block().call(
        I64,
        "js_string_slice",
        &[(I64, &handle), (I32, "0"), (I32, length)],
    );
    let prefix = nanbox_string_inline(ctx.block(), &prefix);
    let cut_pred = ctx.block().label.clone();
    ctx.block().br(&done_label);

    ctx.current_block = done_idx;
    let value = ctx
        .block()
        .phi(DOUBLE, &[(&lhs, &kept_pred), (&prefix, &cut_pred)]);
    group.adopt_emitted(ctx, Repr::Boxed, &value, true)
}

/// Evaluating `part` of an append chain, or converting its value, can collect.
fn append_part_may_collect(ctx: &FnCtx<'_>, part: &Expr) -> bool {
    operand_may_collect(ctx, part) || chain_part_needs_default_primitive(ctx, part)
}

/// Lower `str = str + a + b + ...` without allocating the `a + b + ...`
/// suffix first. The first array element is an owner read of `str`, so it
/// retains the unique-string bit; the runtime either grows that value in
/// place or allocates the complete result once.
pub(crate) fn lower_string_self_append_chain(
    ctx: &mut FnCtx<'_>,
    local_id: u32,
    suffix_parts: &[&Expr],
) -> Result<String> {
    debug_assert!(suffix_parts.len() >= 2);
    debug_assert!(suffix_parts.len() < CONCAT_CHAIN_MAX_PARTS);

    let target = StringAppendTarget::for_local(ctx, local_id)
        .ok_or_else(|| anyhow!("string self-append chain: local {} not in scope", local_id))?;
    let lhs = target.load(ctx)?;
    let lhs_collects = suffix_parts
        .iter()
        .any(|part| append_part_may_collect(ctx, part));
    let mut length = length_before_rhs(ctx, local_id, &lhs, suffix_parts, append_part_may_collect);
    let converts_lhs = chain_part_needs_default_primitive(ctx, &Expr::LocalGet(local_id));

    with_rooted_group(ctx, suffix_parts.len() + 1, |ctx, group| {
        let mut lhs_root = group.adopt_emitted(ctx, Repr::Boxed, &lhs, lhs_collects);
        let mut suffix_roots = Vec::with_capacity(suffix_parts.len());
        for (index, part) in suffix_parts.iter().enumerate() {
            let later_collects = suffix_parts[index + 1..]
                .iter()
                .any(|later| append_part_may_collect(ctx, later));
            let converts = chain_part_needs_default_primitive(ctx, part);
            let mut value = lower_expr(ctx, part)?;
            // Each `+` converts its operand before the next one is evaluated.
            if converts {
                value = emit_to_primitive_for_add_tested(ctx, &value, true);
            }
            let protect = later_collects || length.is_some();
            let first = index == 0 && converts_lhs;
            suffix_roots.push(group.adopt(ctx, part, &value, protect || first));
            // The first `+` converts `s` after it has evaluated its right
            // operand, which is a string: `s` is not known to be one.
            if first {
                if let Some(length) = &length {
                    lhs_root = cut_to_length_before_rhs(ctx, group, lhs_root, length);
                }
                let lhs = group.reread_emitted(ctx, lhs_root);
                let lhs = emit_to_primitive_for_add_tested(ctx, &lhs, true);
                lhs_root = group.adopt_emitted(ctx, Repr::Boxed, &lhs, protect);
                length = length.map(|_| heap_string_length(ctx, &lhs));
            }
        }
        if let Some(length) = &length {
            lhs_root = cut_to_length_before_rhs(ctx, group, lhs_root, length);
        }

        let mut values = Vec::with_capacity(suffix_parts.len() + 1);
        values.push(group.reread_emitted(ctx, lhs_root));
        for root in suffix_roots {
            values.push(group.reread(ctx, root)?);
        }
        let result = emit_string_append_chain(ctx, &values);
        target.store(ctx, &result)?;
        Ok(result)
    })
}

/// Repsel Phase 3a: is this expression PROVEN to lower to a heap-tagged
/// (`STRING_TAG`) NaN-box — never SSO bits, never a non-string? String
/// literals load the interned pool handle (`@.str.N.handle`, always a heap
/// `StringHeader` from `js_string_from_bytes`). Deliberately NOT included:
/// `Binary Add` string results — the pairwise concat lowering returns
/// `js_string_concat_box`, which assembles ≤5-byte ASCII results as SSO bits —
/// and, since #10762, `String(x)` / `${x}` for the same reason: they lower to
/// `js_string_coerce_box` / `js_template_string_coerce_box`, which return a
/// short number's text as SSO bits. Those two are proven STRINGS, just not
/// proven HEAP strings, so they take the two-arm dispatch below instead.
fn proven_heap_string_operand(_ctx: &FnCtx<'_>, e: &Expr) -> bool {
    match e {
        // A short ASCII literal's value is its inline string, not the pool's
        // heap string (`short_string::canonical_literal`).
        Expr::String(s) => crate::expr::short_string::canonical_literal(s).is_none(),
        Expr::WtfString(_) => true,
        Expr::Conditional {
            then_expr,
            else_expr,
            ..
        } => {
            proven_heap_string_operand(_ctx, then_expr)
                && proven_heap_string_operand(_ctx, else_expr)
        }
        _ => false,
    }
}

/// Repsel Phase 3a: operand → raw `StringHeader*` handle for the string
/// helpers, tag-dispatched:
///
/// - proven heap-tagged operand (see `proven_heap_string_operand`) → inline
///   `bitcast; and POINTER_MASK` — zero calls;
/// - canonical-Str `LocalGet`, or a `String(x)` / `${x}` coercion (a proven
///   string that may be SSO, #10762) → 2-arm dispatch: heap `STRING_TAG`
///   bits → bare `and POINTER_MASK` (hot arm, no call); anything else (SSO
///   bits, annotation lie) → the legacy `js_get_string_pointer_unified` (which
///   interns SSO — cold);
/// - everything else (or flag off) → the legacy unified call, unchanged.
///
/// #7128: the two arms are on separate knobs, because only the second one is
/// about a selected representation. The proven-heap arm keys on the operand's
/// static type and fires with zero canonical-`Str` locals in the program.
pub(crate) fn str_operand_handle_tag_dispatched(
    ctx: &mut FnCtx<'_>,
    object: &Expr,
    recv_box: &str,
) -> String {
    use crate::nanbox::POINTER_MASK_I64;
    // A literal: the pool's heap string of its text, whose value may be its
    // inline string (the same text). One load, no call.
    if let Expr::String(s) = object {
        if crate::expr::short_string::canonical_literal(s).is_some() {
            return crate::expr::short_string::literal_pool_handle(ctx, s);
        }
    }
    if crate::expr::static_string_lowering_enabled() && proven_heap_string_operand(ctx, object) {
        let bits = ctx.block().bitcast_double_to_i64(recv_box);
        return ctx.block().and(I64, &bits, POINTER_MASK_I64);
    }
    let canonical = crate::expr::canonical_str_locals_enabled()
        && matches!(
            object, Expr::LocalGet(id) if crate::expr::local_is_canonical_str(ctx, *id)
        );
    let coerced = crate::expr::static_string_lowering_enabled()
        && matches!(
            object,
            Expr::StringCoerce(_) | Expr::TemplateStringCoerce(_)
        );
    if !canonical && !coerced {
        return unbox_str_handle(ctx.block(), recv_box);
    }
    let bits = ctx.block().bitcast_double_to_i64(recv_box);
    let tag = ctx.block().lshr(I64, &bits, "48");
    let is_heap = ctx
        .block()
        .icmp_eq(I64, &tag, crate::nanbox::STRING_TAG_TOP16_I64);

    let heap_idx = ctx.new_block("strrecv.heap");
    let cold_idx = ctx.new_cold_block("strrecv.cold");
    let merge_idx = ctx.new_block("strrecv.merge");
    let heap_label = ctx.block_label(heap_idx);
    let cold_label = ctx.block_label(cold_idx);
    let merge_label = ctx.block_label(merge_idx);
    ctx.block().cond_br(&is_heap, &heap_label, &cold_label);

    ctx.current_block = heap_idx;
    let h_heap = ctx.block().and(I64, &bits, POINTER_MASK_I64);
    let heap_pred = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = cold_idx;
    let h_cold = unbox_str_handle(ctx.block(), recv_box);
    let cold_pred = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    ctx.block()
        .phi(I64, &[(&h_heap, &heap_pred), (&h_cold, &cold_pred)])
}

/// `s += rhs` for a local selected from a declared string type. Runtime tags,
/// not the annotation, choose the actual `+` operator (#7841). Canonical-Str locals and
/// ordinary boxed locals both use this inline dispatch, so disabling representation
/// selection cannot introduce a wrong answer.
///
/// - **both heap** (`STRING_TAG` on both sides): `and POINTER_MASK` →
///   `js_string_append(h, h)` → `or STRING_TAG` — the hot accumulator-loop
///   arm; keeps the refcount==1 in-place append (every alias demote site is
///   untouched by this phase, so `let b = a` still demotes first).
/// - **both strings, SSO involved**: `js_string_concat_box(box, box)` —
///   SSO-aware pairwise concat, assembles ≤5-byte ASCII results inline and
///   never mutates in place. No per-op heap materialization of SSO bits
///   (RFC §4 "short-string values stay by-value").
/// - **anything else** (a lying `string` annotation):
///   `js_dynamic_string_or_number_add`, without any prior ToString coercion.
fn lower_tag_dispatched_str_self_append(
    ctx: &mut FnCtx<'_>,
    local_id: u32,
    rhs: &Expr,
    target: &StringAppendTarget,
) -> Result<String> {
    use crate::nanbox::{
        POINTER_MASK_I64, POINTER_TAG_TOP16_I64 as TAG_POINTER,
        SHORT_STRING_TAG_TOP16_I64 as TAG_SSO_STR, STRING_TAG_TOP16_I64 as TAG_HEAP_STR,
    };

    if !is_string_expr(ctx, rhs) && !is_string_claim(ctx, rhs) {
        // Snapshot lhs before evaluating rhs, as compound assignment requires.
        // Test the destination tag (and the rhs object-pointer tag) before any
        // ToString call. A pointer rhs needs Add's default-hint ToPrimitive, so
        // it joins the dynamic arm; primitive rhs values keep the old direct
        // coercion + in-place append sequence.
        let lhs_box = target.load(ctx)?;
        let protect_lhs = operand_may_collect(ctx, rhs);
        let length = length_before_rhs(ctx, local_id, &lhs_box, &[rhs], operand_may_collect);
        return with_rooted_group(ctx, 0, |ctx, group| {
            let mut lhs_root = group.adopt_emitted(ctx, Repr::Boxed, &lhs_box, protect_lhs);
            let mut rhs_box = lower_expr(ctx, rhs)?;
            if let Some(length) = &length {
                let rhs_root = group.adopt_emitted(ctx, Repr::Boxed, &rhs_box, true);
                lhs_root = cut_to_length_before_rhs(ctx, group, lhs_root, length);
                rhs_box = group.reread_emitted(ctx, rhs_root);
            }
            let lhs_box = group.reread_emitted(ctx, lhs_root);
            let bits_d = ctx.block().bitcast_double_to_i64(&lhs_box);
            let tag_d = ctx.block().lshr(I64, &bits_d, "48");
            let d_heap = ctx.block().icmp_eq(I64, &tag_d, TAG_HEAP_STR);

            let dheap_idx = ctx.new_block("strapp.dheap");
            let append_idx = ctx.new_block("strapp.append");
            let dynamic_idx = ctx.new_cold_block("strapp.dynamic");
            let merge_idx = ctx.new_block("strapp.merge");
            let dheap_label = ctx.block_label(dheap_idx);
            let append_label = ctx.block_label(append_idx);
            let dynamic_label = ctx.block_label(dynamic_idx);
            let merge_label = ctx.block_label(merge_idx);
            ctx.block().cond_br(&d_heap, &dheap_label, &dynamic_label);

            ctx.current_block = dheap_idx;
            let bits_r = ctx.block().bitcast_double_to_i64(&rhs_box);
            let tag_r = ctx.block().lshr(I64, &bits_r, "48");
            let r_pointer = ctx.block().icmp_eq(I64, &tag_r, TAG_POINTER);
            ctx.block()
                .cond_br(&r_pointer, &dynamic_label, &append_label);

            ctx.current_block = append_idx;
            let r_handle = ctx
                .block()
                .call(I64, "js_jsvalue_to_string", &[(DOUBLE, &rhs_box)]);
            // The coercion can collect. If rhs evaluation needed an old-value
            // root, re-read it; otherwise rhs was inert and the local slot is
            // still the same value, so reload its GC-updated bits directly.
            let lhs_after_coercion = if protect_lhs {
                group.reread_emitted(ctx, lhs_root)
            } else {
                target.load(ctx)?
            };
            let bits_d_after = ctx.block().bitcast_double_to_i64(&lhs_after_coercion);
            let h_d = ctx.block().and(I64, &bits_d_after, POINTER_MASK_I64);
            let h_new = ctx.block().call(
                I64,
                "js_string_append_known_heap",
                &[(I64, &h_d), (I64, &r_handle)],
            );
            let box_append = nanbox_string_inline(ctx.block(), &h_new);
            let append_pred = ctx.block().label.clone();
            ctx.block().br(&merge_label);

            ctx.current_block = dynamic_idx;
            // The conversion of an object can run code that appends to `s`.
            crate::expr::emit_string_addref_if_heap_string(ctx, &lhs_box);
            let box_dynamic = ctx.block().call(
                DOUBLE,
                "js_dynamic_string_or_number_add",
                &[(DOUBLE, &lhs_box), (DOUBLE, &rhs_box)],
            );
            let dynamic_pred = ctx.block().label.clone();
            ctx.block().br(&merge_label);

            ctx.current_block = merge_idx;
            let new_box = ctx.block().phi(
                DOUBLE,
                &[(&box_append, &append_pred), (&box_dynamic, &dynamic_pred)],
            );
            target.store(ctx, &new_box)?;
            Ok(new_box)
        });
    }

    // A string rhs, proven or only declared: its tag is tested below.
    // Compound assignment still snapshots lhs before rhs;
    // a collecting rhs therefore gets a temporary root for that old value.
    //
    // Arm layout — the load-bearing property is that a HEAP destination
    // ALWAYS reaches `js_string_append` (whose refcount==1 in-place path is
    // what makes accumulator loops amortized O(n)). Routing a heap-dest /
    // SSO-rhs iteration through `js_string_concat_box` instead would copy
    // the whole accumulator every time a ≤5-byte part arrives — O(n²).
    //
    //   dest heap, rhs heap  → append(h, h)                 (hot, no calls)
    //   dest heap, rhs SSO   → unified(rhs), append(h, h)   (still in-place)
    //   dest heap, rhs lie   → dynamic `+`                  (cold)
    //   dest other           → js_string_concat_box          (SSO-aware and
    //                          total: lies delegate to dynamic `+`)
    let lhs_box = target.load(ctx)?;
    let protect_lhs = operand_may_collect(ctx, rhs);
    let length = length_before_rhs(ctx, local_id, &lhs_box, &[rhs], operand_may_collect);
    with_rooted_group(ctx, 0, |ctx, group| {
        let mut lhs_root = group.adopt_emitted(ctx, Repr::Boxed, &lhs_box, protect_lhs);
        let mut rhs_box = lower_expr(ctx, rhs)?;
        if let Some(length) = &length {
            let rhs_root = group.adopt_emitted(ctx, Repr::Boxed, &rhs_box, true);
            lhs_root = cut_to_length_before_rhs(ctx, group, lhs_root, length);
            rhs_box = group.reread_emitted(ctx, rhs_root);
        }
        let lhs_box = group.reread_emitted(ctx, lhs_root);
        let bits_d = ctx.block().bitcast_double_to_i64(&lhs_box);
        let bits_r = ctx.block().bitcast_double_to_i64(&rhs_box);
        let tag_d = ctx.block().lshr(I64, &bits_d, "48");
        let tag_r = ctx.block().lshr(I64, &bits_r, "48");
        let d_heap = ctx.block().icmp_eq(I64, &tag_d, TAG_HEAP_STR);

        let dheap_idx = ctx.new_block("strapp.dheap");
        let heap_idx = ctx.new_block("strapp.heap");
        let rnotheap_idx = ctx.new_block("strapp.rnotheap");
        let rsso_idx = ctx.new_block("strapp.rsso");
        let dynamic_idx = ctx.new_cold_block("strapp.dynamic");
        let dother_idx = ctx.new_block("strapp.dother");
        let merge_idx = ctx.new_block("strapp.merge");
        let dheap_label = ctx.block_label(dheap_idx);
        let heap_label = ctx.block_label(heap_idx);
        let rnotheap_label = ctx.block_label(rnotheap_idx);
        let rsso_label = ctx.block_label(rsso_idx);
        let dynamic_label = ctx.block_label(dynamic_idx);
        let dother_label = ctx.block_label(dother_idx);
        let merge_label = ctx.block_label(merge_idx);
        ctx.block().cond_br(&d_heap, &dheap_label, &dother_label);

        // The load-bearing hot arm remains exactly one tag check followed by
        // raw handle masks and the in-place append call.
        ctx.current_block = dheap_idx;
        let r_heap = ctx.block().icmp_eq(I64, &tag_r, TAG_HEAP_STR);
        ctx.block().cond_br(&r_heap, &heap_label, &rnotheap_label);

        ctx.current_block = heap_idx;
        let h_d = ctx.block().and(I64, &bits_d, POINTER_MASK_I64);
        let h_r = ctx.block().and(I64, &bits_r, POINTER_MASK_I64);
        let h_new = ctx.block().call(
            I64,
            "js_string_append_known_heap",
            &[(I64, &h_d), (I64, &h_r)],
        );
        let box_heap = nanbox_string_inline(ctx.block(), &h_new);
        let heap_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = rnotheap_idx;
        let r_sso = ctx.block().icmp_eq(I64, &tag_r, TAG_SSO_STR);
        ctx.block().cond_br(&r_sso, &rsso_label, &dynamic_label);

        ctx.current_block = rsso_idx;
        let r_handle = unbox_str_handle(ctx.block(), &rhs_box);
        let lhs_after_materialize = if protect_lhs {
            group.reread_emitted(ctx, lhs_root)
        } else {
            target.load(ctx)?
        };
        let bits_d_after = ctx.block().bitcast_double_to_i64(&lhs_after_materialize);
        let h_d_after = ctx.block().and(I64, &bits_d_after, POINTER_MASK_I64);
        let h_sso = ctx.block().call(
            I64,
            "js_string_append_known_heap",
            &[(I64, &h_d_after), (I64, &r_handle)],
        );
        let box_sso = nanbox_string_inline(ctx.block(), &h_sso);
        let rsso_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = dynamic_idx;
        // The conversion of an object can run code that appends to `s`.
        if !string_value_is_runtime_guaranteed(ctx, rhs) {
            crate::expr::emit_string_addref_if_heap_string(ctx, &lhs_box);
        }
        let box_dynamic = ctx.block().call(
            DOUBLE,
            "js_dynamic_string_or_number_add",
            &[(DOUBLE, &lhs_box), (DOUBLE, &rhs_box)],
        );
        let dynamic_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = dother_idx;
        let box_other = ctx.block().call(
            DOUBLE,
            "js_string_concat_box",
            &[(DOUBLE, &lhs_box), (DOUBLE, &rhs_box)],
        );
        let dother_pred = ctx.block().label.clone();
        ctx.block().br(&merge_label);

        ctx.current_block = merge_idx;
        let new_box = ctx.block().phi(
            DOUBLE,
            &[
                (&box_heap, &heap_pred),
                (&box_sso, &rsso_pred),
                (&box_dynamic, &dynamic_pred),
                (&box_other, &dother_pred),
            ],
        );
        target.store(ctx, &new_box)?;
        Ok(new_box)
    })
}

/// Lower `string + non_string` (or vice versa) concat with runtime
/// coercion of the non-string side. The non-string operand passes through
/// `js_jsvalue_to_string` which inspects its NaN tag and produces the
/// canonical JS string form (numbers via the formatter at
/// `crates/perry-runtime/src/value.rs:825`, booleans → `"true"`/`"false"`,
/// objects → `"[object Object]"`, etc.).
///
/// The string-typed side still uses the fast inline `bitcast double → i64;
/// and POINTER_MASK_I64` unbox; only the non-string side pays the function
/// call. Both operand handles then feed `js_string_concat`.
pub(crate) fn lower_string_coerce_concat(
    ctx: &mut FnCtx<'_>,
    left: &Expr,
    right: &Expr,
    l_is_string: bool,
    r_is_string: bool,
) -> Result<String> {
    // #6951: `l_box` is a heap string in an SSA register while `right` is
    // lowered. If `right` allocates (`"tag" + f()`), a collection sweeps the
    // left operand and the concat reads freed memory — a segfault, not a
    // dropped character. `with_operands_rooted` emits nothing at all when
    // `right` provably cannot collect, which is the common `"user_" + i` case,
    // and it owns the release on all three exits — including the two early
    // returns below, which is where #7462's "released on one arm" lived.
    with_operands_rooted(ctx, &[left, right], |ctx, values| {
        coerce_concat_body(
            ctx,
            left,
            right,
            &values[0],
            &values[1],
            l_is_string,
            r_is_string,
        )
    })
}

/// The body of [`lower_string_coerce_concat`], below its operand roots.
///
/// A separate function rather than a closure body so the three arms keep their
/// indentation — and so the ONE place that still needs a nested scope (the
/// both-non-string fallback, whose left coercion has to survive the right
/// coercion) reads as the exception it is.
#[allow(clippy::too_many_arguments)]
fn coerce_concat_body(
    ctx: &mut FnCtx<'_>,
    left: &Expr,
    right: &Expr,
    l_box: &str,
    r_box: &str,
    l_is_string: bool,
    r_is_string: bool,
) -> Result<String> {
    // Issue #58: fused string+value concat — when one side is a string
    // and the other is not, use the fused runtime call that collapses
    // js_jsvalue_to_string + js_string_concat into a single allocation
    // for number operands (the common `"item_" + i` pattern).
    if l_is_string && !r_is_string {
        // #7837: `l_is_string` may be nothing more than `let l: string`, and a
        // declared type is not enforced at runtime. This arm chooses the
        // OPERATOR, not just a representation — `s + 7` on a slot holding `42`
        // must answer `49`, not `"427"` — and the strict lowering below cannot
        // recover: it unboxes to a `StringHeader*` first, so the tag the
        // decision needs is gone before the helper sees it. Hand the box over
        // instead and let the helper pick. One predictable compare inside a
        // call that already allocates; no codegen diamond, so the honest
        // shape's fused single-allocation concat is untouched.
        if crate::type_analysis::string_proof_is_declared_only(ctx, left) {
            let blk = ctx.block();
            return Ok(blk.call(
                DOUBLE,
                "js_string_add_value",
                &[(DOUBLE, l_box), (DOUBLE, r_box)],
            ));
        }
        // `"" + n` on a number: the small-integer text is built inline
        // (#10762); anything else takes the fused call below.
        if matches!(left, Expr::String(prefix) if prefix.is_empty())
            && crate::type_analysis::is_numeric_expr(ctx, right)
        {
            return crate::expr::number_to_string_inline::emit_number_to_string_inline(
                ctx,
                r_box,
                |ctx| {
                    let l_handle = str_operand_handle_tag_dispatched(ctx, left, l_box);
                    Ok(ctx.block().call(
                        DOUBLE,
                        "js_string_concat_value_box",
                        &[(I64, &l_handle), (DOUBLE, r_box)],
                    ))
                },
            );
        }
        // Literal prefix + proven-small value: the per-site table keeps the
        // hot key off the runtime entirely (`concat_site_cache.rs`).
        if let Some(value) =
            crate::concat_site_cache::try_lower_concat_site_cached(ctx, left, right, l_box, r_box)?
        {
            return Ok(value);
        }
        // A non-empty ASCII source literal as the prefix: its bytes, length
        // and UTF-16 length go to the runtime as constants, so the call skips
        // the prefix validation, ASCII scan and header reads (JST slice 3).
        // Same answers and the same memo consultation as the fused call below.
        if let Expr::String(prefix) = left {
            if !prefix.is_empty() && prefix.is_ascii() && prefix.len() < (1 << 31) {
                if let Some(literal) = chain_literal_part(ctx, left) {
                    return Ok(ctx.block().call(
                        DOUBLE,
                        "js_string_concat_lit_value_box",
                        &[
                            (I64, &literal_address_operand(&literal)),
                            (I64, &literal_value_meta_operand(&literal)),
                            (DOUBLE, r_box),
                        ],
                    ));
                }
            }
        }
        // Issue #214: SSO-safe unbox; repsel Phase 3a: inline `bitcast+and`
        // for proven-heap operands (string literals — the `"user_" + i`
        // shape) and tag-dispatch for canonical-Str locals.
        //
        // The `_box` twin returns the result NaN-boxed directly and takes
        // the SSO arm for ≤5-ASCII-byte results, giving `"k" + i` computed
        // keys content-stable bits (so dynamic-key write ICs and the
        // megamorphic stub can hit) with zero allocation.
        let l_handle = str_operand_handle_tag_dispatched(ctx, left, l_box);
        let blk = ctx.block();
        return Ok(blk.call(
            DOUBLE,
            "js_string_concat_value_box",
            &[(I64, &l_handle), (DOUBLE, r_box)],
        ));
    }

    if !l_is_string && r_is_string {
        // #7837, mirrored: see the left-string arm above.
        if crate::type_analysis::string_proof_is_declared_only(ctx, right) {
            let blk = ctx.block();
            return Ok(blk.call(
                DOUBLE,
                "js_value_add_string",
                &[(DOUBLE, l_box), (DOUBLE, r_box)],
            ));
        }
        // Issue #214: SSO-safe unbox; repsel Phase 3a: see above.
        let r_handle = str_operand_handle_tag_dispatched(ctx, right, r_box);
        let blk = ctx.block();
        let result_handle = blk.call(
            I64,
            "js_value_concat_string",
            &[(DOUBLE, l_box), (I64, &r_handle)],
        );
        return Ok(crate::expr::nanbox_string_result(blk, &result_handle));
    }

    // Both non-string (shouldn't normally reach here) — fall back to
    // the generic path.
    let l_handle = ctx
        .block()
        .call(I64, "js_jsvalue_to_string", &[(DOUBLE, l_box)]);
    // The coercion of the right operand allocates, and `l_handle` is a bare
    // string address in an SSA register — root it across that call (#6951).
    // It is an EMITTED value (a coercion result, not a lowered `Expr`), so the
    // group is the only form that can take it.
    with_rooted_group(ctx, 0, |ctx, group| {
        let l_root = group.adopt_emitted(ctx, Repr::Ptr, &l_handle, true);
        let r_handle = ctx
            .block()
            .call(I64, "js_jsvalue_to_string", &[(DOUBLE, r_box)]);
        let l_handle = group.reread_emitted(ctx, l_root);
        let blk = ctx.block();
        let result_handle = blk.call(
            I64,
            "js_string_concat",
            &[(I64, &l_handle), (I64, &r_handle)],
        );
        Ok(crate::expr::nanbox_string_result(blk, &result_handle))
    })
}

/// Lower a static `s1 + s2` string concatenation. Both operands must
/// already be statically string-typed (caller's responsibility — see
/// `is_string_expr`).
///
/// Pattern:
/// ```llvm
/// ; %l_box and %r_box are NaN-boxed strings (double values with STRING_TAG)
/// %l_bits = bitcast double %l_box to i64
/// %l_handle = and i64 %l_bits, 281474976710655   ; POINTER_MASK_I64
/// %r_bits = bitcast double %r_box to i64
/// %r_handle = and i64 %r_bits, 281474976710655
/// %result_handle = call i64 @js_string_concat(i64 %l_handle, i64 %r_handle)
/// %result_box = call double @js_nanbox_string(i64 %result_handle)
/// ```
///
/// The bitcast+and is the inline-fast unboxing pattern. We avoid calling
/// the slower `js_nanbox_get_pointer` (which does the same thing in Rust)
/// to keep concat hot-path overhead minimal.
pub(crate) fn lower_string_concat(
    ctx: &mut FnCtx<'_>,
    left: &Expr,
    right: &Expr,
) -> Result<String> {
    // #6951: same hazard as `lower_string_coerce_concat` — the left operand is
    // a heap string in an SSA register across the right operand's evaluation.
    // A `charAt` operand answers an inline string here, so the pair below
    // can be built at the site (`expr/short_string.rs`).
    crate::expr::short_string::with_char_operands(&[left, right], || {
        with_operands_rooted(ctx, &[left, right], |ctx, values| {
            // SSO-aware: the operands go NaN-boxed, so SSO operands stay
            // inline (no materialise-to-heap defeat) and the result is
            // NaN-boxed — SSO when the total fits 5 bytes, heap-pointer
            // otherwise. Saves up to 3 heap allocations per concat on hot
            // paths like ABC451D's recursive `before + after` (1.4M concats
            // with 1-9 byte operands). Two inline ASCII operands of at most
            // five bytes together are joined at the site; every other pair
            // calls `js_string_concat_box`.
            Ok(crate::expr::short_string::emit_concat_pair(
                ctx, &values[0], &values[1],
            ))
        })
    })
}

/// Cap the per-call part count for the n-way fold. Must match the
/// runtime's `MAX_PARTS` in `js_string_concat_chain`. 32 covers every
/// realistic CSV / log-line / template chain in user code.
pub(crate) const CONCAT_CHAIN_MAX_PARTS: usize = 32;

/// Try to flatten a left-spine of `Binary { Add }` nodes where every Add
/// has at least one statically-string operand. Returns the parts in
/// left-to-right (source-order) order. Returns `None` if the chain is
/// shorter than the existing pairwise fast path's preference, has too
/// many parts, or contains an Add node where neither side is statically
/// string (which would risk numeric semantics under JS spec).
///
/// Caller passes the OUTERMOST Add's children. If the outermost Add's
/// left child is itself a string-shaped Add, we recurse into it; right
/// children are always leaves in our flat representation.
pub(crate) fn flatten_string_add_chain<'a>(
    ctx: &FnCtx<'_>,
    left: &'a Expr,
    right: &'a Expr,
) -> Option<Vec<&'a Expr>> {
    use perry_hir::BinaryOp;

    let mut parts: Vec<&Expr> = Vec::with_capacity(8);
    parts.push(right);

    // Walk down the left spine. At each step, the current `cur` was the
    // left child of an Add we already accepted — so we know `cur + ...`
    // is string-shaped at the level above. We need each Add we descend
    // INTO to itself be string-shaped (≥1 statically-string operand), so
    // the entire chain has unambiguous string semantics.
    let mut cur: &Expr = left;
    loop {
        match cur {
            Expr::Binary {
                op: BinaryOp::Add,
                left: l,
                right: r,
                ..
            } => {
                let l_str = crate::type_analysis::string_value_is_runtime_guaranteed(ctx, l);
                let r_str = crate::type_analysis::string_value_is_runtime_guaranteed(ctx, r);
                if !l_str && !r_str {
                    // Stop the descent — this Add isn't unambiguously
                    // string-shaped. Treat the entire `cur` subtree as
                    // one opaque part.
                    parts.push(cur);
                    break;
                }
                parts.push(r);
                cur = l;
                if parts.len() >= CONCAT_CHAIN_MAX_PARTS {
                    return None;
                }
            }
            _ => {
                parts.push(cur);
                break;
            }
        }
    }

    parts.reverse();
    Some(parts)
}

/// Lower a flat parts list to a single `js_string_concat_chain` call.
/// Each part is lowered to its NaN-boxed value, then stored into a
/// stack-allocated `[CONCAT_CHAIN_MAX_PARTS x double]` buffer; we pass
/// the base pointer + N to the runtime helper, which produces a single
/// allocation containing the entire concatenated result.
///
/// The buffer is fixed-size (always sized to MAX_PARTS) and hoisted to
/// the function entry block via `alloca_entry_array`. A non-entry-block
/// alloca lowers to a runtime `sub %rsp, N` with no matching restore;
/// inside a loop body that's a stack leak (issue #167 — same shape that
/// blew up `buf.readInt32BE` in tight loops). Function-entry allocas
/// run once at prologue and the slot dominates every reachable use.
/// One per-function buffer is shared across all chain call sites — fine
/// because each chain call writes its parts and immediately calls into
/// the runtime helper before any other call site can clobber the slots.
/// Drop a `StringCoerce` wrapper the chain helper's own formatting makes
/// redundant.
///
/// The template desugaring wraps every substitution in `TemplateStringCoerce` so it is
/// toString-first rather than `+`'s valueOf-first (#6078). But
/// `js_string_concat_chain` formats each part itself, and for two kinds of part
/// its formatting IS `ToString`: a value already proven a string (the coercion
/// is the identity) and a number that cannot be a heap pointer — the helper
/// runs `format_number_into`, which `stack_number_formatting_matches_js_format_f64`
/// pins to `js_format_f64`, i.e. `Number::toString` including the ryu-js
/// tie-break and the exponent thresholds (#3987).
///
/// For those, the wrapper only mints an intermediate heap string for the helper
/// to copy and immediately drop: `` `${s}:${n}` `` spent 338 instructions per
/// call in `js_number_to_string` -> `js_string_from_bytes_with_capacity` ->
/// `string_storage_alloc` doing exactly that.
///
/// The non-pointer-by-construction arm covers a value the codegen dataflow
/// itself proved numeric (an integer-range local, a raw i32 counter slot).
/// [`crate::type_analysis::is_declared_number_expr`] widens this to a
/// DECLARED-only `number` local too — a plain `n: number` parameter that
/// codegen has no runtime or dataflow proof for, only the erased annotation
/// (#8105-shaped: the overwhelmingly common template-substitution shape, and
/// the one `stable_local_type_proof` never covers for an ordinary
/// unspecialized function body, since that map starts empty precisely so a
/// lying annotation can't be mistaken for a proof). Trusting it here is sound
/// for the SAME reason `is_declared_string_expr` already trusts a declared
/// `string` a few call sites up the stack (`expr/binary.rs`): the receiving
/// helper does its own tag dispatch, not `js_string_concat_chain`'s directly.
/// Every one of `js_string_coerce`'s non-plain-number arms — pointer,
/// short-string, BigInt, int32 class-ref — either returns a literal
/// ("undefined"/"null"/"true"/"false") that `js_string_concat_chain`'s
/// classify loop's fallback ALSO returns, or forwards to the exact same
/// `js_jsvalue_to_string`/`js_string_materialize_to_heap` that classify loop
/// fallback calls too. So for a lying `number` annotation whose runtime value
/// is anything else, `js_string_concat_chain` reproduces `js_string_coerce`'s
/// output byte-for-byte via that shared fallback — only a genuine number (the
/// overwhelmingly common case) additionally gets the fast, allocation-free
/// `format_number_into` path instead of a throwaway heap string. Only an
/// object with `valueOf`/`toString` needs its own live-dataflow proof rather
/// than the declared check, because `String(obj)` and `+`'s ToPrimitive can
/// disagree — but `js_string_coerce`'s object arm ITSELF forwards to
/// `js_jsvalue_to_string`, matching classify loop's fallback exactly, so even
/// that case stays correct for explicit String coercion. Template coercion
/// cannot use declared-number trust: a lying annotation may contain a Symbol,
/// which implicit ToString must reject before the concat helper sees it.
fn chain_part_without_redundant_coerce<'a>(ctx: &FnCtx<'_>, part: &'a Expr) -> &'a Expr {
    let (inner, is_template) = match part {
        Expr::StringCoerce(inner) => (inner, false),
        Expr::TemplateStringCoerce(inner) => (inner, true),
        _ => return part,
    };
    let is_string = crate::type_analysis::string_value_is_runtime_guaranteed(ctx, inner);
    let is_plain_number = (crate::type_analysis::is_numeric_expr(ctx, inner)
        && crate::expr::expr_produces_non_pointer_bits_by_construction(ctx, inner))
        || (!is_template && crate::type_analysis::is_declared_number_expr(ctx, inner));
    if is_string || is_plain_number {
        inner
    } else {
        part
    }
}

/// A template substitution already performs ToString (string hint) while it
/// is evaluated. An ordinary `+` operand instead needs ToPrimitive(default),
/// unless its runtime value is already known to be primitive.
fn chain_part_needs_default_primitive(ctx: &FnCtx<'_>, part: &Expr) -> bool {
    !matches!(part, Expr::StringCoerce(_))
        && !crate::type_analysis::string_value_is_runtime_guaranteed(ctx, part)
        && !crate::expr::expr_produces_non_pointer_bits_by_construction(ctx, part)
}

/// A string literal operand of a concat chain, passed to the runtime as
/// `(rodata address, byte length, UTF-16 length)` instead of as a heap handle.
/// The bytes are the literal's own `.str.N.bytes` constant, which the module
/// already emits for the string pool; nothing is recorded per site.
#[derive(Clone)]
pub(crate) struct LiteralPart {
    /// The literal's text as a constant `i64` address operand.
    address: String,
    byte_len: usize,
    utf16_len: usize,
    /// The literal's header would pass the concat memo's admission test: it is
    /// created at run time, not placed in the program image.
    memo_eligible: bool,
}

/// One operand of `js_string_concat_parts`.
pub(crate) enum ConcatPartArg {
    Value(String),
    Literal(LiteralPart),
}

/// The literal form of `part`, when it is a source string literal. A source
/// `Expr::String` is valid UTF-8 with no lone surrogate (`Expr::WtfString` is
/// the other kind and stays a value operand).
pub(crate) fn chain_literal_part(ctx: &mut FnCtx<'_>, part: &Expr) -> Option<LiteralPart> {
    let Expr::String(text) = part else {
        return None;
    };
    let utf16_len = text.encode_utf16().count();
    if text.len() >= (1 << 31) || utf16_len >= (1 << 31) {
        return None;
    }
    let idx = ctx.strings.intern(text);
    let entry = ctx.strings.entry(idx);
    // An executable's literals are image-resident string objects: the text is
    // the 20 bytes after the record's `StringHeader`, already in the binary.
    // Pointing at it adds no data. A library output (`dylib`/`staticlib`)
    // creates its literals at run time and keeps the pool's `.rodata` bytes.
    let address = if ctx.strings.image_literals() {
        format!(
            "ptrtoint (ptr getelementptr (i8, ptr {}, i64 20) to i64)",
            crate::codegen::string_pool_image_pointer(entry)
        )
    } else {
        format!("ptrtoint (ptr @{} to i64)", entry.bytes_global)
    };
    Some(LiteralPart {
        address,
        byte_len: entry.byte_len,
        utf16_len,
        memo_eligible: !ctx.strings.image_literals(),
    })
}

/// Whether `part` is a source string literal `chain_literal_part` accepts.
pub(crate) fn is_chain_literal(part: &Expr) -> bool {
    matches!(part, Expr::String(text)
        if text.len() < (1 << 31) && text.encode_utf16().count() < (1 << 31))
}

/// The literal's address as a constant operand.
pub(crate) fn literal_address_operand(literal: &LiteralPart) -> String {
    literal.address.clone()
}

/// `byte_len | utf16_len << 32`, as the signed immediate the IR spells.
pub(crate) fn literal_meta_operand(literal: &LiteralPart) -> String {
    let meta = (literal.byte_len as u64) | ((literal.utf16_len as u64) << 32);
    (meta as i64).to_string()
}

/// The `js_string_concat_lit_value_box` form: `literal_meta_operand` plus bit
/// 63 when the memo may be consulted (`CONCAT_LIT_MEMO_ELIGIBLE`).
pub(crate) fn literal_value_meta_operand(literal: &LiteralPart) -> String {
    let meta = (literal.byte_len as u64)
        | ((literal.utf16_len as u64) << 32)
        | if literal.memo_eligible { 1 << 63 } else { 0 };
    (meta as i64).to_string()
}

/// True when `bits` may need ToPrimitive / may be a Symbol: everything except
/// a plain number, a heap string and an inline string. Those three are
/// primitive and never a Symbol. INT32-tagged values stay on the call because
/// a class reference is an INT32 class id (#9087), and so do pointers, BigInts,
/// undefined/null/booleans and handles.
fn emit_value_needs_conversion(ctx: &mut FnCtx<'_>, bits: &str) -> String {
    use crate::nanbox::{SHORT_STRING_TAG_TOP16_I64, STRING_TAG_TOP16_I64};
    let blk = ctx.block();
    let plain = crate::codegen::emit_plain_number_bits_test(blk, bits);
    let top16 = blk.lshr(I64, bits, "48");
    let is_string = blk.icmp_eq(I64, &top16, STRING_TAG_TOP16_I64);
    let is_inline = blk.icmp_eq(I64, &top16, SHORT_STRING_TAG_TOP16_I64);
    let skip = blk.or(crate::types::I1, &plain, &is_string);
    let skip = blk.or(crate::types::I1, &skip, &is_inline);
    blk.xor(crate::types::I1, &skip, "true")
}

/// `js_to_primitive_default_for_add(raw)` behind one inline test of the live
/// bits: a plain number, heap string or inline string is its own primitive, and
/// never a Symbol. `throw_if_symbol`: the `+` ends with this conversion, so a
/// Symbol throws here.
fn emit_to_primitive_for_add_tested(
    ctx: &mut FnCtx<'_>,
    raw: &str,
    throw_if_symbol: bool,
) -> String {
    let bits = ctx.block().bitcast_double_to_i64(raw);
    let needs = emit_value_needs_conversion(ctx, &bits);
    let call_idx = ctx.new_block("cat.prim.call");
    let merge_idx = ctx.new_block("cat.prim.merge");
    let call_label = ctx.block_label(call_idx);
    let merge_label = ctx.block_label(merge_idx);
    let pred = ctx.block().label.clone();
    ctx.block().cond_br(&needs, &call_label, &merge_label);

    ctx.current_block = call_idx;
    let converted = ctx
        .block()
        .call(DOUBLE, "js_to_primitive_default_for_add", &[(DOUBLE, raw)]);
    if throw_if_symbol {
        ctx.block()
            .call_void("js_add_throw_if_symbol", &[(DOUBLE, &converted)]);
    }
    let call_pred = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    ctx.block()
        .phi(DOUBLE, &[(raw, &pred), (&converted, &call_pred)])
}

/// `js_add_throw_if_symbol(value)` behind the same inline test.
fn emit_symbol_check_tested(ctx: &mut FnCtx<'_>, value: &str) {
    let bits = ctx.block().bitcast_double_to_i64(value);
    let needs = emit_value_needs_conversion(ctx, &bits);
    let call_idx = ctx.new_block("cat.sym.call");
    let done_idx = ctx.new_block("cat.sym.done");
    let call_label = ctx.block_label(call_idx);
    let done_label = ctx.block_label(done_idx);
    ctx.block().cond_br(&needs, &call_label, &done_label);
    ctx.current_block = call_idx;
    ctx.block()
        .call_void("js_add_throw_if_symbol", &[(DOUBLE, value)]);
    ctx.block().br(&done_label);
    ctx.current_block = done_idx;
}

/// A part that cannot be a Symbol: a literal, a proven runtime string, or a
/// value whose bits are non-pointer by construction.
fn chain_part_cannot_be_symbol(ctx: &FnCtx<'_>, part: &Expr, literal: bool) -> bool {
    literal
        || matches!(part, Expr::String(_) | Expr::WtfString(_))
        || crate::type_analysis::string_value_is_runtime_guaranteed(ctx, part)
        || crate::expr::expr_produces_non_pointer_bits_by_construction(ctx, part)
}

pub(crate) fn lower_string_concat_chain(ctx: &mut FnCtx<'_>, parts: &[&Expr]) -> Result<String> {
    debug_assert!(parts.len() >= 2);
    debug_assert!(parts.len() <= CONCAT_CHAIN_MAX_PARTS);
    let needs_primitive: Vec<bool> = parts
        .iter()
        .map(|part| chain_part_needs_default_primitive(ctx, part))
        .collect();
    let parts: Vec<&Expr> = parts
        .iter()
        .map(|part| chain_part_without_redundant_coerce(ctx, part))
        .collect();
    let parts = parts.as_slice();
    // A literal has no value to convert, root or check: it goes to the runtime
    // as constant data. It is still LOWERED in its source position, and the
    // result simply unused, so the string pool interns literals in exactly the
    // order it always did (the image layout, and every address derived from
    // it, stays the same); the dead handle load is removed by the optimizer.
    let is_literal: Vec<bool> = parts.iter().map(|part| is_chain_literal(part)).collect();

    if needs_primitive.iter().any(|needed| *needed) {
        let may_be_symbol: Vec<bool> = parts
            .iter()
            .zip(&is_literal)
            .map(|(part, literal)| !chain_part_cannot_be_symbol(ctx, part, *literal))
            .collect();
        return with_rooted_group(ctx, parts.len() + 2, |ctx, group| {
            // For the first Add, both operands are evaluated before either is
            // coerced. Later parts are evaluated and coerced one at a time,
            // before the next Add's right operand is evaluated.
            let mut first = Vec::with_capacity(2);
            for (part, literal) in parts.iter().zip(&is_literal).take(2) {
                let raw = lower_expr(ctx, part)?;
                if *literal {
                    first.push(None);
                    continue;
                }
                first.push(Some(group.adopt_emitted(ctx, Repr::Boxed, &raw, true)));
            }

            let mut converted = Vec::with_capacity(parts.len());
            for i in 0..parts.len() {
                if !is_literal[i] {
                    let raw = if i < 2 {
                        group.reread_emitted(ctx, first[i].expect("value part has a root"))
                    } else {
                        lower_expr(ctx, parts[i])?
                    };
                    let value = if needs_primitive[i] {
                        emit_to_primitive_for_add_tested(ctx, &raw, false)
                    } else {
                        raw
                    };
                    converted.push(Some(group.adopt_emitted(ctx, Repr::Boxed, &value, true)));
                } else {
                    if i >= 2 {
                        lower_expr(ctx, parts[i])?;
                    }
                    converted.push(None);
                }
                // A Symbol throws only after both operands of this Add have
                // been converted. Do that check after the head pair, then
                // after each later right operand and before the next one.
                // An operand that cannot be a Symbol carries no check at all;
                // any other is checked behind an inline test of its bits.
                if i == 1 {
                    for index in 0..2 {
                        if let (true, Some(root)) = (may_be_symbol[index], converted[index]) {
                            let value = group.reread_emitted(ctx, root);
                            emit_symbol_check_tested(ctx, &value);
                        }
                    }
                } else if i > 1 {
                    if let (true, Some(root)) = (may_be_symbol[i], converted[i]) {
                        let value = group.reread_emitted(ctx, root);
                        emit_symbol_check_tested(ctx, &value);
                    }
                }
            }
            let mut lowered = Vec::with_capacity(parts.len());
            for (index, root) in converted.into_iter().enumerate() {
                lowered.push(match root {
                    Some(root) => ConcatPartArg::Value(group.reread_emitted(ctx, root)),
                    None => ConcatPartArg::Literal(
                        chain_literal_part(ctx, parts[index]).expect("literal part"),
                    ),
                });
            }
            Ok(emit_string_concat_parts(ctx, &lowered))
        });
    }

    // Lower each part first (in source order); side effects must fire
    // left-to-right per JS spec. #6951: that ordering is exactly what makes
    // every earlier part a heap value in an SSA register across every later
    // part's evaluation — this is the template-literal / log-line shape, and
    // one allocating interpolation was enough to sweep the parts already
    // lowered. Parts that nothing allocating follows emit no rooting calls.
    with_operands_rooted(ctx, parts, |ctx, lowered| {
        let args: Vec<ConcatPartArg> = parts
            .iter()
            .zip(lowered)
            .map(|(part, value)| match chain_literal_part(ctx, part) {
                Some(literal) => ConcatPartArg::Literal(literal),
                None => ConcatPartArg::Value(value.clone()),
            })
            .collect();
        Ok(emit_string_concat_parts(ctx, &args))
    })
}

/// Emit the parts buffer for `js_string_concat_parts`: two words per operand,
/// `{bits, -1}` for a value and `{rodata address, byte_len | utf16_len << 32}`
/// for a literal. The buffer is hoisted to the entry block like the chain's
/// (issue #167).
pub(crate) fn emit_string_concat_parts(ctx: &mut FnCtx<'_>, parts: &[ConcatPartArg]) -> String {
    debug_assert!(parts.len() >= 2);
    debug_assert!(parts.len() <= CONCAT_CHAIN_MAX_PARTS);
    let n = parts.len();
    let buf_reg = ctx.func.alloca_entry_array(I64, 2 * CONCAT_CHAIN_MAX_PARTS);
    let blk = ctx.block();
    for (i, part) in parts.iter().enumerate() {
        let word = blk.gep(I64, &buf_reg, &[(I64, &(2 * i).to_string())]);
        let meta = blk.gep(I64, &buf_reg, &[(I64, &(2 * i + 1).to_string())]);
        match part {
            ConcatPartArg::Value(value) => {
                let bits = blk.bitcast_double_to_i64(value);
                blk.store(I64, &bits, &word);
                blk.store(I64, "-1", &meta);
            }
            ConcatPartArg::Literal(literal) => {
                blk.store(I64, &literal_address_operand(literal), &word);
                blk.store(I64, &literal_meta_operand(literal), &meta);
            }
        }
    }
    let base_i64 = blk.next_reg();
    blk.emit_raw(format!("{} = ptrtoint ptr {} to i64", base_i64, buf_reg));
    // A count the runtime has a specialized entry for takes it (the count is
    // then a constant of the callee); any other count takes the generic entry.
    let result_handle = if (2..=5).contains(&n) {
        blk.call(
            I64,
            &format!("js_string_concat_parts_{n}"),
            &[(I64, &base_i64)],
        )
    } else {
        blk.call(
            I64,
            "js_string_concat_parts",
            &[(I64, &base_i64), (I32, &n.to_string())],
        )
    };
    crate::expr::nanbox_string_result(blk, &result_handle)
}

/// Emit the shared stack-buffer + runtime-call core for values that have
/// already been lowered, coerced where required, and re-read from their roots.
///
/// `String.prototype.concat` needs this lower-level entry point because its
/// arguments are evaluated first and then `ToString`-coerced left-to-right.
/// Each coercion needs a fresh root re-read of the raw value, which is more
/// than `with_operands_rooted`'s single re-read point can provide.
pub(crate) fn emit_string_concat_chain(ctx: &mut FnCtx<'_>, parts: &[String]) -> String {
    debug_assert!(parts.len() >= 2);
    debug_assert!(parts.len() <= CONCAT_CHAIN_MAX_PARTS);

    let n = parts.len();
    // Hoist the buffer to the function entry block. Issue #167.
    let buf_reg = ctx.func.alloca_entry_array(DOUBLE, CONCAT_CHAIN_MAX_PARTS);
    let blk = ctx.block();
    for (i, val) in parts.iter().enumerate() {
        let slot = blk.gep(DOUBLE, &buf_reg, &[(I64, &format!("{}", i))]);
        blk.store(DOUBLE, val, &slot);
    }
    // Pass the array's base pointer as i64 (codegen ABI uses i64 for
    // raw pointer args matching the existing `js_string_concat` shape).
    let base_i64 = blk.next_reg();
    blk.emit_raw(format!("{} = ptrtoint ptr {} to i64", base_i64, buf_reg));

    let result_handle = blk.call(
        I64,
        "js_string_concat_chain",
        &[(I64, &base_i64), (I32, &format!("{}", n))],
    );
    crate::expr::nanbox_string_result(blk, &result_handle)
}

/// Emit the shared parts buffer for an accumulator chain. `parts[0]` is the
/// binding's owner read rather than an ordinary `LocalGet`, which is what lets
/// the runtime preserve unique ownership across loop iterations.
fn emit_string_append_chain(ctx: &mut FnCtx<'_>, parts: &[String]) -> String {
    debug_assert!(parts.len() >= 3);
    debug_assert!(parts.len() <= CONCAT_CHAIN_MAX_PARTS);

    let n = parts.len();
    let buf_reg = ctx.func.alloca_entry_array(DOUBLE, CONCAT_CHAIN_MAX_PARTS);
    let blk = ctx.block();
    for (i, val) in parts.iter().enumerate() {
        let slot = blk.gep(DOUBLE, &buf_reg, &[(I64, &i.to_string())]);
        blk.store(DOUBLE, val, &slot);
    }
    let base_i64 = blk.next_reg();
    blk.emit_raw(format!("{} = ptrtoint ptr {} to i64", base_i64, buf_reg));
    let result_handle = blk.call(
        I64,
        "js_string_append_chain",
        &[(I64, &base_i64), (I32, &n.to_string())],
    );
    nanbox_string_inline(blk, &result_handle)
}
