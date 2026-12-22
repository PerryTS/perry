//! Literals, variables, update, DateNow.
//!
//! Extracted from `expr/mod.rs` to keep that file under the 2000-line cap.
//! Pure mechanical move — match arm bodies are verbatim copies, called from
//! `lower_expr`'s outer dispatch.

use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::{BinaryOp, Expr, UpdateOp};

use crate::lower_string_concat::{
    can_lower_string_self_append, flatten_string_add_chain, lower_string_self_append,
    lower_string_self_append_chain,
};
use crate::nanbox::double_literal;
use crate::type_analysis::{is_map_expr, is_set_expr, receiver_class_name};
use crate::types::{DOUBLE, I32, I64};

use super::{
    can_lower_expr_as_i32_in_current_region, emit_gated_root_nanbox_store,
    emit_root_nanbox_store_for_expr, emit_root_nanbox_store_on_block, emit_shadow_slot_clear,
    emit_shadow_slot_update_for_expr, lower_expr, lower_expr_as_i32, lower_pod_local_reassignment,
    materialize_pod_value_copy, nanbox_string_inline, FnCtx, TrustedBoxCapturePtr,
};

pub(super) mod facts_const_number;
#[cfg(test)]
mod postfix_update_root_tests;

/// Only TDZ-capable source bindings need a named accessor. Ordinary boxes
/// retain their existing ABI; trusted inline loads pass the name only on
/// their cold TDZ arm. Names come from permanent, GC-rooted string globals.
fn emit_box_read(ctx: &mut FnCtx<'_>, id: u32, ptr: &str, trusted: bool) -> String {
    let base = if trusted {
        "js_box_get_bits_trusted"
    } else {
        "js_box_get_bits"
    };
    if let Some(name) = ctx.strings.tdz_binding_names.get(&id).cloned() {
        let index = ctx.strings.intern(&name);
        let global = format!("@{}", ctx.strings.entry(index).handle_global);
        let name = ctx.block().load(DOUBLE, &global);
        ctx.block().call(
            I64,
            &format!("{base}_named"),
            &[(I64, ptr), (DOUBLE, &name)],
        )
    } else {
        ctx.block().call(I64, base, &[(I64, ptr)])
    }
}

/// Read a boxed local in the function that owns its slot.
///
/// The slot holds what this function stored there: the box it allocated for
/// the binding, or the entry sentinel (`0` / `TAG_UNDEFINED`, #4926) before
/// the box exists. The checked accessor `js_box_get_bits` rejects anything
/// that is not an unforwarded `GC_TYPE_BOX` cell of one payload word and
/// throws for a TDZ read; every one of those answers is decided here from the
/// cell itself, inline: the range test rejects the sentinels, one header-word
/// compare checks kind, forwarded bit and size, and the value is one load.
/// The accessor runs only when a test fails (the sentinel, a TDZ read), so
/// its answers are unchanged; a hot read (`node` in solid's `runTop`, a
/// parameter that a closure captures and the body reassigns) no longer pays
/// the call and its allocator range probe.
fn emit_local_box_read(ctx: &mut FnCtx<'_>, id: u32, box_ptr: &str) -> String {
    use crate::expr::receiver_range::{emit_field_ptr, HANDLE_FLOOR};
    use crate::runtime_abi::{GC_FLAG_FORWARDED, GC_HEADER_SIZE, GC_TYPE_BOX};
    // GcHeader word: obj_type (byte 0), gc_flags (byte 1), _reserved (2..4),
    // size (4..8). Compare kind, the forwarded bit and the size; ignore the
    // mark/arena flags and the reserved bits.
    let header_mask =
        (0xFFFF_FFFF_0000_0000u64 | (u64::from(GC_FLAG_FORWARDED) << 8) | 0xFF) as i64;
    let header_box = (((GC_HEADER_SIZE as u64 + 8) << 32) | u64::from(GC_TYPE_BOX)) as i64;
    let cell_idx = ctx.new_block("local_box.cell");
    let value_idx = ctx.new_block("local_box.value");
    let slow_idx = ctx.new_block("local_box.checked");
    let merge_idx = ctx.new_block("local_box.read");
    let cell_label = ctx.block_label(cell_idx);
    let value_label = ctx.block_label(value_idx);
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);
    let biased = {
        let blk = ctx.block();
        let biased = blk.sub(I64, box_ptr, &HANDLE_FLOOR.to_string());
        let span = ((1u64 << 48) - HANDLE_FLOOR).to_string();
        let in_heap = blk.icmp_ult(I64, &biased, &span);
        blk.cond_br(&in_heap, &cell_label, &slow_label);
        biased
    };
    ctx.current_block = cell_idx;
    {
        let blk = ctx.block();
        let header_ptr = emit_field_ptr(blk, &biased, -(GC_HEADER_SIZE as i64));
        let header = blk.load(I64, &header_ptr);
        let kind = blk.and(I64, &header, &header_mask.to_string());
        let is_box = blk.icmp_eq(I64, &kind, &header_box.to_string());
        blk.cond_br(&is_box, &value_label, &slow_label);
    }
    ctx.current_block = value_idx;
    // A cell no `PreallocateTdzBoxes` seeds never holds the dead-zone
    // sentinel (`codegen::tdz_names`): its value needs no test.
    let may_tdz = ctx.strings.tdz_seeded.contains(&id);
    let bits = {
        let blk = ctx.block();
        let value_ptr = emit_field_ptr(blk, &biased, 0);
        let bits = blk.load(I64, &value_ptr);
        if may_tdz {
            let is_tdz = blk.icmp_eq(I64, &bits, crate::nanbox::TAG_TDZ_I64);
            blk.cond_br(&is_tdz, &slow_label, &merge_label);
        } else {
            blk.br(&merge_label);
        }
        bits
    };
    let value_end = ctx.block().label.clone();
    ctx.current_block = slow_idx;
    let slow_bits = emit_box_read(ctx, id, box_ptr, false);
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);
    ctx.current_block = merge_idx;
    ctx.block()
        .phi(I64, &[(&bits, &value_end), (&slow_bits, &slow_end)])
}

/// Load the current value from a compiler-proven raw box capture.
///
/// The exact-arrow resolver has already validated `capture.ptr`, so the hot
/// path is a direct cell load. Preserve lexical TDZ behavior with a cold call
/// to the existing trusted accessor only for the reserved sentinel; that
/// helper owns both ReferenceError construction and Perry's internal TDZ
/// suppression window semantics.
///
/// A binding no `PreallocateTdzBoxes` seeds (a `var`, a function
/// declaration, a lexical binding no hoisted closure can read early) has no
/// dead zone in its cell: the read is the load alone.
fn load_trusted_box_capture_bits(
    ctx: &mut FnCtx<'_>,
    id: u32,
    capture: &TrustedBoxCapturePtr,
) -> String {
    let bits = ctx.block().load(I64, &capture.ptr);
    if !ctx.strings.tdz_seeded.contains(&id) {
        return bits;
    }
    let is_tdz = ctx.block().icmp_eq(I64, &bits, crate::nanbox::TAG_TDZ_I64);
    let slow_idx = ctx.new_block("trusted_box.tdz");
    let merge_idx = ctx.new_block("trusted_box.read");
    let slow_label = ctx.block_label(slow_idx);
    let merge_label = ctx.block_label(merge_idx);
    let fast_label = ctx.block().label.clone();
    ctx.block().cond_br(&is_tdz, &slow_label, &merge_label);

    ctx.current_block = slow_idx;
    // The trusted accessor throws for a real TDZ read (and can allocate while
    // constructing the error). A versioned-loop clone must poison its caller
    // before entering that observable cold arm, just like a PIC miss or
    // dynamic `+` fallback.
    crate::expr::emit_versioned_loop_callback_deopt(ctx);
    let slow_bits = emit_box_read(ctx, id, &capture.cell_bits, true);
    let slow_end = ctx.block().label.clone();
    ctx.block().br(&merge_label);

    ctx.current_block = merge_idx;
    ctx.block()
        .phi(I64, &[(&bits, &fast_label), (&slow_bits, &slow_end)])
}

/// Store `bits` into a compiler-proven raw box capture's cell. The cell holds
/// a live value, so the slot barrier runs BEFORE the store: its SATB half logs
/// the word the store drops (a marking cycle reaches nothing else that does),
/// and its generational half remembers the cell for a young child. The parent
/// is the box, or the scope object that holds the binding's slot; the same
/// shape as `scope_env::access::write_bits`.
fn store_captured_cell(ctx: &mut FnCtx<'_>, capture: &TrustedBoxCapturePtr, bits: &str) {
    // Abrupt RHS completion performed no store (see `emit_write_barrier`).
    if ctx.block().is_terminated() {
        return;
    }
    super::emit_write_barrier_slot_value_and_generation_tested(
        ctx,
        &capture.bits,
        &capture.bits,
        &capture.cell_bits,
        bits,
        "capture_set",
        super::SlotStore::Overwrite,
    );
    let ptr = ctx.block().inttoptr(I64, &capture.cell_bits);
    // GC_STORE_AUDIT(BARRIERED): the `capture_set` slot barrier above ran first.
    ctx.block().store(I64, bits, &ptr);
}

/// A box, closure cell, or module root is the storage for the source binding,
/// not an alias of the string it currently owns. An ordinary read extracts a
/// second copy of that value, so demote a heap string before it can outlive the
/// cell and be silently changed by a later in-place append (#8432).
///
/// The append lowering reads these targets directly and therefore deliberately
/// bypasses this rule. Limit the call to declared-string bindings: only those
/// bindings can select in-place append, and erased annotations remain safe
/// because the runtime helper checks the live tag.
/// Read capture slot `capture_idx` of the running closure as raw bits, inline.
///
/// `js_closure_get_capture_bits` is a null test, a bounds test against the
/// header's capture count, and one load. Inside a closure body neither test
/// can fail: `closure_ptr` is the rooted `%this_closure` (re-read by
/// `current_closure_ptr_value`, so a relocation is already accounted for), and
/// `capture_idx` is the index this compiler assigned when it laid the closure
/// out — the same layout `codegen/closure.rs` walks at entry for boxed
/// captures. A benchmark loop closure reading its captured world/entities on
/// every iteration paid a call per read; this is the load the call did.
fn load_closure_capture_bits_inline(
    ctx: &mut FnCtx<'_>,
    closure_ptr: &str,
    capture_idx: u32,
) -> String {
    let capture_idx = super::private_resume_frame::slot_index(ctx, capture_idx);
    let offset = super::private_resume_frame::slot_offset(ctx, &capture_idx);
    let blk = ctx.block();
    let slot_addr = blk.add(I64, closure_ptr, &offset.to_string());
    let slot_ptr = blk.inttoptr(I64, &slot_addr);
    blk.load(I64, &slot_ptr)
}

/// The private continuation proves this capture layout and index. Birth
/// selects the existing generic JSValue scan for its fixed slots, so writes
/// need no dynamic mask updates. The exact generation-gated barrier remains.
fn store_generator_state_slot(
    ctx: &mut FnCtx<'_>,
    closure_ptr: &str,
    capture_idx: u32,
    value: &str,
    pointer_free: bool,
) -> Result<()> {
    if ctx.private_resume_frame {
        return super::private_resume_frame::store_slot(ctx, capture_idx, value, pointer_free);
    }
    let bits = ctx.block().bitcast_double_to_i64(value);
    if pointer_free {
        let capture_idx = super::private_resume_frame::slot_index(ctx, capture_idx);
        let offset = super::private_resume_frame::slot_offset(ctx, &capture_idx);
        let address = ctx.block().add(I64, closure_ptr, &offset.to_string());
        let ptr = ctx.block().inttoptr(I64, &address);
        // The value publishes no edge, but the slot's old word may be one:
        // the SATB arm logs it while a cycle marks
        // (`private_resume_frame::store_slot`'s shape).
        super::write_barrier::emit_satb_numeric_overwrite_barrier(
            ctx,
            closure_ptr,
            &address,
            &bits,
            "gen_slot.num",
        );
        // GC_STORE_AUDIT(BARRIERED): the SATB arm above ran first; the value's
        // construction proves this write publishes no edge.
        ctx.block().store(I64, &bits, &ptr);
        return Ok(());
    }
    let capture_idx = super::private_resume_frame::slot_index(ctx, capture_idx);
    ctx.block().call_void(
        "js_generator_set_slot",
        &[
            (I64, closure_ptr),
            (I32, &capture_idx.to_string()),
            (I64, &bits),
        ],
    );
    Ok(())
}

/// The one funnel for the sole-owner state `js_string_append` grows in place
/// (#16029): a sole-owned string is named by exactly one binding, the one the
/// append writes, so every read of that binding that can hand the value on
/// (a call argument or receiver, a return, a binding, a store, a capture, an
/// operator that yields its operand) marks the string held here, before the
/// value reaches any holder. Skipped: the append's own owner read
/// (`StringAppendTarget::load`), and the reads that yield only a fact about
/// the string (`FnCtx::non_escaping_read_of`): `.length`, an operand of a
/// comparison, a test (`if (s)`, `!s`), and the receiver of a string method
/// whose result is not a string and whose builtin never hands the receiver to
/// user code ([`receiver_free_string_method`]).
///
/// Captured, boxed and module bindings take the demote on every read of a
/// string binding; a plain slot can name a sole-owned string only when a
/// self-append writes it (`StringAppendLocals::is_append_target`), so only
/// those reads pay the inline tag test.
pub(crate) fn demote_extracted_string_binding(ctx: &mut FnCtx<'_>, id: u32, value: &str) {
    if ctx.non_escaping_read_of != Some(id) && string_read_marks_held(ctx, id) {
        super::helpers::emit_string_addref_if_heap_string(ctx, value);
    }
}

/// The value of a self-append (`x += s`) is the string the binding now
/// holds, possibly sole-owned: when the expression's value is used
/// (`t = (x += s)`, `f(x += s)`), it is a second name for that string, so it
/// is marked held exactly as a read of the binding would be. A statement
/// append (the accumulator loop) hands its value to no one and marks nothing.
fn mark_used_append_value(ctx: &mut FnCtx<'_>, value: &str, value_discarded: bool) {
    if !value_discarded {
        super::helpers::emit_string_addref_if_heap_string(ctx, value);
    }
}

/// Lower `f` with the reads of `id` in it taken as non-escaping
/// (`FnCtx::non_escaping_read_of`). The caller passes an expression whose
/// every read of `id` yields only a fact about the string.
pub(crate) fn with_non_escaping_read<T>(
    ctx: &mut FnCtx<'_>,
    id: u32,
    f: impl FnOnce(&mut FnCtx<'_>) -> T,
) -> T {
    let saved = ctx.non_escaping_read_of.replace(id);
    let result = f(ctx);
    ctx.non_escaping_read_of = saved;
    result
}

/// The binding a comparison reads only to compare: an operand that is
/// exactly `LocalGet(id)` while the other operand reads `id` nowhere and
/// leaves its string as it is ([`operand_keeps_string`]): a comparison yields
/// a boolean, and no step of it hands an operand string to user code
/// (`s === f(s)` keeps its argument read marking).
pub(crate) fn compare_operand_read(ctx: &FnCtx<'_>, left: &Expr, right: &Expr) -> Option<u32> {
    let direct = |direct: &Expr, other: &Expr| match direct {
        Expr::LocalGet(id) if !expr_reads(other, *id) && operand_keeps_string(ctx, other, *id) => {
            Some(*id)
        }
        _ => None,
    };
    direct(left, right).or_else(|| direct(right, left))
}

/// Does evaluating `operand` (and coercing its value) after an unmarked read
/// of `id` leave the string that read took as it is? An append to a
/// sole-owned string grows it in place, so the earlier read would see the
/// grown string. A plain slot is written only by its own function's
/// assignments, so an operand that assigns `id` nowhere keeps it. Any other
/// binding (a capture, a box, a module binding) is written by whatever code
/// the operand runs, a call or a coercion's `valueOf` / `toString`, so only an
/// operand that runs no user code keeps it: a primitive literal, `id.length`,
/// and a binary operation on those.
pub(crate) fn operand_keeps_string(ctx: &FnCtx<'_>, operand: &Expr, id: u32) -> bool {
    if persistent_binding(ctx, id) {
        runs_no_user_code(operand, id)
    } else {
        !expr_assigns(operand, id)
    }
}

fn runs_no_user_code(expr: &Expr, id: u32) -> bool {
    match expr {
        Expr::Undefined
        | Expr::Null
        | Expr::Bool(_)
        | Expr::Number(_)
        | Expr::Integer(_)
        | Expr::String(_) => true,
        Expr::PropertyGet {
            object, property, ..
        } => property == "length" && matches!(object.as_ref(), Expr::LocalGet(read) if *read == id),
        Expr::Binary { left, right, .. } => {
            runs_no_user_code(left, id) && runs_no_user_code(right, id)
        }
        _ => false,
    }
}

fn expr_assigns(expr: &Expr, id: u32) -> bool {
    if matches!(expr, Expr::LocalSet(set, _) | Expr::Update { id: set, .. } if *set == id) {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        found = found || expr_assigns(child, id);
    });
    found
}

fn expr_reads(expr: &Expr, id: u32) -> bool {
    if matches!(expr, Expr::LocalGet(read) if *read == id) {
        return true;
    }
    let mut found = false;
    perry_hir::walker::walk_expr_children(expr, &mut |child| {
        found = found || expr_reads(child, id);
    });
    found
}

/// A string method whose result is a number or a boolean and whose builtin
/// hands the receiver to no user code (an argument's coercion runs on the
/// argument, and `String.prototype` members cannot be replaced in a compiled
/// program): its receiver read yields only a fact about the string.
pub(crate) fn receiver_free_string_method(property: &str) -> bool {
    matches!(
        property,
        "indexOf"
            | "lastIndexOf"
            | "includes"
            | "startsWith"
            | "endsWith"
            | "charCodeAt"
            | "codePointAt"
            | "localeCompare"
    )
}

/// Does a read of `id` that hands the value on mark a sole-owned string held
/// ([`demote_extracted_string_binding`])? A body made of such a read is more
/// than its loads, so `codegen::closure::returned_capture` does not answer
/// for it.
pub(crate) fn string_read_marks_held(ctx: &FnCtx<'_>, id: u32) -> bool {
    (persistent_binding(ctx, id) || ctx.string_accumulator_locals.is_append_target(&id))
        && (matches!(ctx.local_type_hint(&id), Some(HirType::String))
            || ctx.string_accumulator_locals.is_accumulator(&id))
}

/// A binding other code can write: a capture, a box or a module binding.
fn persistent_binding(ctx: &FnCtx<'_>, id: u32) -> bool {
    ctx.closure_captures.contains_key(&id)
        || ctx.boxed_vars.contains(&id)
        || ctx.module_globals.contains_key(&id)
}

/// Set operations still recognized by the legacy `typeof` fold.
fn is_set_method_name(name: &str) -> bool {
    matches!(
        name,
        "has" | "add" | "delete" | "clear" | "forEach" | "entries" | "values" | "keys"
    )
}

/// #1380: method names addressable on a `Map` instance, used by the
/// `typeof map.<name>` fold (same rationale as `is_set_method_name`).
fn is_map_method_name(name: &str) -> bool {
    matches!(
        name,
        "has" | "get" | "set" | "delete" | "clear" | "forEach" | "entries" | "values" | "keys"
    )
}

fn is_headers_method_name(name: &str) -> bool {
    matches!(
        name,
        "append"
            | "delete"
            | "entries"
            | "forEach"
            | "get"
            | "getSetCookie"
            | "has"
            | "keys"
            | "set"
            | "Symbol.iterator"
            | "@@iterator"
            | "values"
    )
}

fn is_headers_instance_method(ctx: &FnCtx<'_>, object: &Expr, property: &str) -> bool {
    is_headers_method_name(property)
        && matches!(receiver_class_name(ctx, object).as_deref(), Some("Headers"))
        // #6003: a user-defined `class Headers` owns the receiver type —
        // its members are ordinary class members, not the native surface.
        && !ctx.classes.contains_key("Headers")
}

fn is_classic_stream_method_name(name: &str) -> bool {
    matches!(
        name,
        "on" | "addListener"
            | "once"
            | "prependListener"
            | "prependOnceListener"
            | "emit"
            | "listeners"
            | "rawListeners"
            | "eventNames"
            | "listenerCount"
            | "removeListener"
            | "off"
            | "removeAllListeners"
            | "setMaxListeners"
            | "getMaxListeners"
    )
}

fn is_classic_stream_instance_method(ctx: &FnCtx<'_>, object: &Expr, property: &str) -> bool {
    if !is_classic_stream_method_name(property) {
        return false;
    }
    matches!(
        receiver_class_name(ctx, object).as_deref(),
        Some("Readable" | "Writable" | "Duplex" | "Transform" | "PassThrough" | "Stream")
    )
}

fn fs_lchmod_callable_on_target(target_triple: &str) -> bool {
    matches!(
        crate::codegen::target_os_of(target_triple),
        Some("macos" | "ios" | "freebsd" | "netbsd" | "openbsd" | "dragonfly")
    )
}

#[cfg(test)]
mod target_os_tests {
    use super::fs_lchmod_callable_on_target;

    #[test]
    fn lchmod_availability_uses_the_classified_target_os() {
        for target in [
            "aarch64-apple-darwin",
            "arm64-apple-macosx15.0.0",
            "x86_64-unknown-freebsd",
        ] {
            assert!(fs_lchmod_callable_on_target(target), "{target}");
        }
        for target in ["aarch64-unknown-linux-android", "x86_64-pc-windows-msvc"] {
            assert!(!fs_lchmod_callable_on_target(target), "{target}");
        }
    }
}

/// `value_discarded`: the expression is a statement's own expression
/// (`FnCtx::discard_this_expr`), so its value reaches no one.
pub(crate) fn lower(ctx: &mut FnCtx<'_>, expr: &Expr, value_discarded: bool) -> Result<String> {
    match expr {
        Expr::Integer(i) => Ok(double_literal(*i as f64)),
        Expr::Number(f) => Ok(double_literal(*f)),
        // Booleans are NaN-boxed using TAG_TRUE/TAG_FALSE — both are
        // double bit patterns inside the NaN range, emitted as hex
        // literals (LLVM's `0x{16-hex}` form for non-finite doubles).
        Expr::Bool(b) => {
            let tag = if *b {
                crate::nanbox::TAG_TRUE
            } else {
                crate::nanbox::TAG_FALSE
            };
            Ok(double_literal(f64::from_bits(tag)))
        }
        // `undefined` and `null` lower to their NaN-tagged bit patterns.
        Expr::Undefined => Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED))),
        Expr::Null => Ok(double_literal(f64::from_bits(crate::nanbox::TAG_NULL))),
        Expr::NewTarget => Ok(crate::codegen::new_target::current(ctx)),

        // `void <expr>` — evaluate the operand for side effects, return
        // undefined. Used both as `void 0` (a common idiom for `undefined`)
        // and `void (sideEffect = 42)` for discarding an assignment value.
        Expr::Void(operand) => {
            let _ = lower_expr(ctx, operand)?;
            Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
        }

        // `typeof <expr>` — calls js_value_typeof which returns a runtime
        // string handle ("number", "string", "boolean", "undefined",
        // "object", "function"). The result is NaN-boxed with STRING_TAG.
        Expr::TypeOf(operand) => {
            // Issue #574: short-circuit known compile-time shapes that
            // `js_value_typeof` would misclassify because the runtime
            // representation collides with a different tag:
            //
            //   * Namespace ExternFuncRef (`import * as Lib from "./m"`)
            //     lowers as a TAG_TRUE sentinel → typeof reads "boolean".
            //     Emit "object" instead.
            //   * Class refs (local `Expr::ClassRef` and imported
            //     `Expr::ExternFuncRef` resolving via `class_ids`, plus
            //     the namespace-member class case `Lib.A`) lower as
            //     INT32-tagged class ids → typeof reads "number". Emit
            //     "function" to match JS spec for class objects.
            if let Some(value) = lower_typeof_global_operand(ctx, operand)? {
                let handle = ctx
                    .block()
                    .call(I64, "js_value_typeof", &[(DOUBLE, &value)]);
                return Ok(nanbox_string_inline(ctx.block(), &handle));
            }
            let typeof_short_circuit = typeof_compile_time_answer(ctx, operand.as_ref());
            if let Some(s) = typeof_short_circuit {
                let idx = ctx.strings.intern(s);
                let entry = ctx.strings.entry(idx);
                let handle_global = format!("@{}", entry.handle_global);
                return Ok(ctx.block().load(DOUBLE, &handle_global));
            }
            let v = lower_expr(ctx, operand)?;
            let blk = ctx.block();
            let handle = blk.call(I64, "js_value_typeof", &[(DOUBLE, &v)]);
            Ok(nanbox_string_inline(blk, &handle))
        }

        // String literals are pre-allocated at module init via the
        // StringPool's hoisting strategy (see `crate::strings`). At the use
        // site we just load the cached NaN-boxed handle from the pool's
        // `.handle` global. ONE instruction, no per-use allocation.
        Expr::String(s) => {
            // A marked short literal is its inline string (`short_string`).
            if let Some(inline) = super::short_string::inline_literal(expr, s) {
                return Ok(inline);
            }
            // Every other literal of at most five ASCII bytes is its inline
            // string too: one representation per short ASCII text, so `===`
            // against a runtime short string is a bit compare.
            if let Some(inline) = super::short_string::canonical_literal(s) {
                return Ok(inline);
            }
            let idx = ctx.strings.intern(s);
            let entry = ctx.strings.entry(idx);
            // Clone the global name out so we don't keep `entry` borrowed
            // across the call to `ctx.block()` (which mutably borrows
            // `ctx.func`, distinct from `ctx.strings` but the borrow checker
            // sees `entry` as borrowing `ctx`).
            let handle_global = format!("@{}", entry.handle_global);
            Ok(ctx.block().load(DOUBLE, &handle_global))
        }

        // WTF-8 string literals (contain lone surrogates U+D800..U+DFFF).
        // Same hoisting strategy as Expr::String, but initialized via
        // js_string_from_wtf8_bytes which sets STRING_FLAG_HAS_LONE_SURROGATES.
        Expr::WtfString(bytes) => {
            let idx = ctx.strings.intern_wtf8(bytes);
            let entry = ctx.strings.entry(idx);
            let handle_global = format!("@{}", entry.handle_global);
            Ok(ctx.block().load(DOUBLE, &handle_global))
        }

        // -------- Variables --------
        // LocalGet lookup order:
        //   1. Closure captures (when lowering inside a closure body) →
        //      runtime js_closure_get_capture_bits(this_closure, idx)
        //   2. Function-local alloca slots
        //   3. Module-level globals
        //
        // This lets closures read captured outer variables, regular
        // functions read their own params/lets, and any function read
        // module-scope `let`s (the ones in `hir.init` at top level).
        Expr::ScopedTemp { id, value, body } => {
            crate::rooting::lower_scoped_binding(ctx, *id, value, body)
        }
        Expr::LocalGet(id) => {
            crate::codegen::arguments::ensure_arguments_object(ctx, *id);
            if let Some(value) = facts_const_number::read(ctx, *id) {
                return Ok(value);
            }
            // R-INT-CELL: before every capture arm (the trusted-capture arm
            // included), so an int cell's word is never read as a value.
            if crate::scope_env::int_cell::is_int_cell(ctx, *id) {
                return crate::scope_env::int_cell::lower_get_double(ctx, *id);
            }
            if let Some(value) = crate::array_record_stack::read_local(ctx, *id) {
                return Ok(value);
            }
            if let Some(value) = crate::rooting::read_scoped_binding(ctx, *id) {
                return Ok(value);
            }
            if ctx.pod_records.contains_key(id) {
                return materialize_pod_value_copy(ctx, *id);
            }
            // Captured by closure (from outer scope):
            if let Some(&capture_idx) = ctx.closure_captures.get(id) {
                // If the captured id is a boxed var, the capture slot holds a
                // raw box pointer. Read the capture, extract the box pointer,
                // and deref via js_box_get_bits.
                if ctx.boxed_vars.contains(id) {
                    if let Some(capture) = ctx.trusted_box_capture_ptrs.get(id).cloned() {
                        let bits = load_trusted_box_capture_bits(ctx, *id, &capture);
                        let value = ctx.block().bitcast_i64_to_double(&bits);
                        demote_extracted_string_binding(ctx, *id, &value);
                        return Ok(value);
                    }
                    if let Some(bits) = crate::scope_env::access::read_scoped(ctx, *id)? {
                        let value = ctx.block().bitcast_i64_to_double(&bits);
                        demote_extracted_string_binding(ctx, *id, &value);
                        return Ok(value);
                    }
                    let closure_ptr =
                        super::current_closure_ptr_value(ctx, "captured boxed local")?;
                    let word = load_closure_capture_bits_inline(ctx, &closure_ptr, capture_idx);
                    let box_ptr = ctx.block().and(I64, &word, crate::nanbox::POINTER_MASK_I64);
                    let bits = emit_box_read(ctx, *id, &box_ptr, ctx.trusted_box_captures);
                    let value = ctx.block().bitcast_i64_to_double(&bits);
                    demote_extracted_string_binding(ctx, *id, &value);
                    return Ok(value);
                }
                if let Some(value) = super::resume_locals::read_value(ctx, *id) {
                    return Ok(value);
                }
                let closure_ptr = super::current_closure_ptr_value(ctx, "captured local")?;
                let bits = load_closure_capture_bits_inline(ctx, &closure_ptr, capture_idx);
                let value = ctx.block().bitcast_i64_to_double(&bits);
                demote_extracted_string_binding(ctx, *id, &value);
                return Ok(value);
            }
            // Boxed local in enclosing function: load the slot (box
            // pointer), deref via js_box_get_bits.
            //
            // #6369: never for a MODULE GLOBAL. Its storage is the
            // `@perry_global_*` cell, which holds the VALUE — `Stmt::Let`
            // stores it there directly and never allocates a box — so a
            // box deref here would reinterpret e.g. an array pointer as a
            // box pointer. `LocalSet` and `Update` (below) already carry
            // this exclusion; the read path was the odd one out, and it
            // only stayed latent because a module global normally has no
            // `ctx.locals` slot to find. The packed-loop invariant-global
            // read cache installs exactly such a slot (`loops.rs` aliases
            // the global into `ctx.locals` for the duration of the loop),
            // so any module global that landed in the module-wide boxed
            // union — which every closure inherits wholesale — was read
            // back as garbage (`NaN`) there.
            if ctx.boxed_vars.contains(id) && !ctx.module_globals.contains_key(id) {
                if let Some(bits) = crate::scope_env::access::read_scoped(ctx, *id)? {
                    let value = ctx.block().bitcast_i64_to_double(&bits);
                    demote_extracted_string_binding(ctx, *id, &value);
                    return Ok(value);
                }
                if let Some(slot) = ctx.locals.get(id).cloned() {
                    let blk = ctx.block();
                    let box_ptr = blk.load(I64, &slot);
                    let bits = emit_local_box_read(ctx, *id, &box_ptr);
                    let value = ctx.block().bitcast_i64_to_double(&bits);
                    demote_extracted_string_binding(ctx, *id, &value);
                    return Ok(value);
                }
            }
            // A packed clone's element binding has no local slot until the
            // slow clone declares one; inside the clone it lives only in its
            // F64 alloca (`stmt::let_stmt`).
            if !ctx.locals.contains_key(id) {
                if let Some(f64_slot) = ctx.numeric_accumulator_f64_slots.get(id).cloned() {
                    return Ok(ctx.block().load(DOUBLE, &f64_slot));
                }
            }
            // Repsel Phase 1: a canonical-i32 local's ONLY storage is the i32
            // slot — materialize the boxed view (`sitofp`/`uitofp`) here, at
            // the boxed use site.
            if let Some(v) = crate::expr::load_canonical_local_boxed(ctx, *id) {
                return Ok(v);
            }
            if let Some(slot) = ctx.locals.get(id).cloned() {
                // Issue #48: prefer the i32 slot for int32-stable locals so
                // LLVM can promote the alloca to an i32 SSA value and skip the
                // double round-trip. The double slot is still maintained (for
                // closures or escape sites) but mem2reg + DSE will eliminate
                // it when the i32 path covers every read.
                // Unboxed accumulator redirect (packed fast clones): the
                // live value sits in a plain F64 alloca; its bits are the
                // nanbox, so the load IS the value.
                if let Some(f64_slot) = ctx.numeric_accumulator_f64_slots.get(id).cloned() {
                    return Ok(ctx.block().load(DOUBLE, &f64_slot));
                }
                // Materialised receiver descriptor (packed fast clones): the
                // receiver box lives in a promotable precise-root alloca and
                // its descriptor refreshes it at every fired poll.
                if let Some(box_slot) = ctx
                    .receiver_descriptors
                    .rooted_box_slot(*id)
                    .map(str::to_owned)
                {
                    return Ok(ctx.block().load(DOUBLE, &box_slot));
                }
                if let Some(i32_slot) = ctx.i32_counter_slots.get(id).cloned() {
                    let i = ctx.block().load(I32, &i32_slot);
                    let v = if ctx.unsigned_i32_locals.contains(id) {
                        ctx.block().uitofp(I32, &i, DOUBLE)
                    } else {
                        ctx.block().sitofp(I32, &i, DOUBLE)
                    };
                    return Ok(v);
                }
                let value = ctx.block().load(DOUBLE, &slot);
                demote_extracted_string_binding(ctx, *id, &value);
                // R-U32-LANE: the binding's integer, beside its Number.
                crate::expr::exact_local::note_read(ctx, *id, &value);
                Ok(value)
            } else if let Some(global_name) = ctx.module_globals.get(id).cloned() {
                let value =
                    crate::codegen::global_transfer::load_module_global(ctx, *id, &global_name);
                demote_extracted_string_binding(ctx, *id, &value);
                Ok(value)
            } else {
                // Soft fallback: the HIR sometimes carries stale
                // local references that don't correspond to any
                // declared param/let/global in the current scope
                // (curry-style nested closures, async transformer
                // intermediate ids, etc.). Return undefined so
                // compilation succeeds without fabricating a numeric 0.
                Ok(double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED)))
            }
        }

        // `total = expr` — store the new value into the local's alloca slot
        // and return it (matches JS semantics: assignment is an expression
        // whose value is the assigned value).
        //
        // SPECIAL FAST PATH: `x = x + y` where `x` is a string-typed local.
        // Uses
        // `js_string_append` (in-place for refcount=1 unique owners)
        // instead of `js_string_concat` (always allocates). For a 10K-
        // iteration `str = str + "a"` build loop, this turns O(n²) total
        // work into O(n) and is the difference between 700 ms and 200 ms
        // on bench_string_ops.
        Expr::LocalSet(id, value) if crate::scope_env::int_cell::is_int_cell(ctx, *id) => {
            // R-INT-CELL: before every capture arm (see `LocalGet`).
            let lowered = crate::scope_env::int_cell::lower_set(ctx, *id, value)?;
            Ok(crate::native_value::materialize_js_value(
                ctx,
                lowered,
                crate::native_value::MaterializationReason::RuntimeApi,
            ))
        }
        Expr::LocalSet(id, value) => {
            if crate::opt_report::enabled()
                && super::local_is_canonical_str(ctx, *id)
                && !crate::type_analysis::string_value_is_runtime_guaranteed(ctx, value)
            {
                crate::opt_report::unprove_local(*id);
            }
            super::invalidate_local_write_facts(ctx, *id);
            super::record_local_value_alias_for_write(ctx, *id, value.as_ref());
            // INT64D: an i64-slot local takes the integer, or one exact
            // conversion of the double (`int64_local`).
            if let Some(v) = super::int64_local::lower_set(ctx, *id, value, value_discarded)? {
                super::record_int_facts_for_local_set(ctx, *id, value);
                return Ok(v);
            }
            // Unboxed accumulator redirect (packed fast clones): the matcher
            // proved every in-clone write numeric-preserving, so the store is
            // a bare F64 alloca store — no shadow bookkeeping (the real slot
            // holds a stale NUMBER for the clone's duration, consistent with
            // whatever shadow state preceded the loop), no barrier (numbers
            // carry no heap edge). Exits write the value back.
            if let Some(f64_slot) = ctx.numeric_accumulator_f64_slots.get(id).cloned() {
                let v = lower_expr(ctx, value)?;
                // Check mode: the redirected write of a proven local is
                // witnessed like its slot's (`accept_let_value`).
                let v = if crate::verify_facts::enabled() {
                    crate::codegen::facts_number_locals::accept_let_value(ctx, *id, value, v)
                } else {
                    v
                };
                ctx.block().store(DOUBLE, &v, &f64_slot);
                return Ok(v);
            }
            if let Some(v) = lower_pod_local_reassignment(ctx, *id, value)? {
                super::record_native_arena_owner_assignment(ctx, *id, value.as_ref());
                return Ok(v);
            }
            // Detect the `x = x + y` self-append pattern. For a longer
            // left-associated concat (`x = x + a + b + c`), retain `x` as
            // the accumulator and rebuild only `a + b + c` as the append
            // operand. Lowering the whole expression through
            // `js_string_concat_chain` would copy the growing `x` prefix on
            // every loop iteration, turning the otherwise-amortized append
            // path back into O(n^2) work (#8394).
            // The append helper abstracts over plain slots, module roots,
            // closure captures, and variable boxes. Ordinary reads from the
            // latter three storage families demote a heap string to shared;
            // this owner read deliberately bypasses that extraction rule so
            // the binding can retain uniqueness across iterations (#8432).
            // #7841: the tag-dispatched helper validates the destination's
            // current value before choosing append versus ordinary JS `+`.
            // This is therefore a dispatch hint, not a binding proof; using
            // the stable-only query would disable the optimization for every
            // self-append because this `LocalSet` is itself a reassignment.
            if (matches!(ctx.local_type_hint(id), Some(HirType::String))
                || ctx.string_accumulator_locals.is_accumulator(id))
                && can_lower_string_self_append(ctx, *id)
            {
                if let Expr::Binary {
                    op: BinaryOp::Add,
                    left,
                    right,
                    ..
                } = value.as_ref()
                {
                    if let Expr::LocalGet(left_id) = left.as_ref() {
                        if left_id == id {
                            let v = lower_string_self_append(ctx, *id, right)?;
                            emit_shadow_slot_update_for_expr(ctx, *id, &v, value);
                            super::record_native_arena_owner_assignment(ctx, *id, value.as_ref());
                            mark_used_append_value(ctx, &v, value_discarded);
                            return Ok(v);
                        }
                    }

                    // `flatten_string_add_chain` applies the same soundness
                    // rules as the ordinary n-way fold. In particular, it
                    // stops before an Add whose operands do not guarantee
                    // string semantics, so splitting after the leading local
                    // cannot change a numeric `+` into concatenation.
                    let in_loop = ctx
                        .loop_targets
                        .iter()
                        .any(|(continue_label, _, _)| !continue_label.is_empty());
                    let accumulator_parts = if in_loop {
                        flatten_string_add_chain(ctx, left, right).filter(|parts| {
                            parts.len() >= 3
                                && matches!(parts[0], Expr::LocalGet(left_id) if left_id == id)
                        })
                    } else {
                        None
                    };
                    if let Some(parts) = accumulator_parts {
                        let v = lower_string_self_append_chain(ctx, *id, &parts[1..])?;
                        emit_shadow_slot_update_for_expr(ctx, *id, &v, value);
                        super::record_native_arena_owner_assignment(ctx, *id, value.as_ref());
                        mark_used_append_value(ctx, &v, value_discarded);
                        return Ok(v);
                    }
                }
            }

            // Issue #49: integer-arithmetic fast path. When the target has an
            // i32 slot (i.e. it's in `integer_locals`) and every leaf of the
            // rhs can be sourced in i32, emit the whole rhs as i32 and store
            // directly to the i32 slot. Skips the `sitofp→...fadd/fmul...→
            // fptosi` round-trip that the fp path otherwise forces on every
            // `acc = acc + byte * k` iteration. The double slot is maintained
            // via one sitofp per write so non-int readers (e.g. `acc / K`)
            // still see the current value.
            if let Some(i32_slot) = ctx.i32_counter_slots.get(id).cloned() {
                let structurally_i32 = can_lower_expr_as_i32_in_current_region(ctx, value)
                    && !crate::codegen::facts_int32_locals::checked(ctx, *id);
                // Within a stable-packed numeric clone, when `x` is a
                // canonical raw Number, `x | 0` may feed the canonical i32
                // slot directly: materializing a double here only to convert
                // it back would duplicate the spec ToInt32. Keep BOTH gates
                // explicit. Declared Number types are erased, so a local can
                // still hold a String or BigInt at runtime; and other loop
                // clones own narrower indexed-load contracts that their
                // existing assignment lowering must continue to see.
                //
                // The canonical gate is a claim about the VALUE the ordinary
                // lowering of `x` produces, NOT a licence to re-evaluate `x`'s
                // operands natively — see the lowering below.
                let explicit_numeric_toint32 = matches!(
                    value.as_ref(),
                    Expr::Binary {
                        op: BinaryOp::BitOr,
                        left,
                        right,
                        ..
                    } if matches!(right.as_ref(), Expr::Integer(0))
                        && crate::type_analysis::expr_produces_canonical_raw_f64(ctx, left)
                ) && !ctx.stable_packed_loop_facts.is_empty()
                    // Check mode witnesses a proven int32 local's interval
                    // on the double path.
                    && !crate::codegen::facts_int32_locals::checked(ctx, *id);
                if !ctx.closure_captures.contains_key(id)
                    && !(ctx.boxed_vars.contains(id) && !ctx.module_globals.contains_key(id))
                    && (structurally_i32 || explicit_numeric_toint32)
                {
                    let v_i32 = if structurally_i32 {
                        lower_expr_as_i32(ctx, value)?
                    } else {
                        // `expr_produces_canonical_raw_f64` vouches for the
                        // RESULT of `x | 0`; it says nothing about `x`'s
                        // OPERANDS. Lowering the tree as native i32 would let
                        // `lower_expr_native_i32`'s i32-chain arm `fptosi`
                        // every operand it cannot lower natively — turning
                        // `h ^ recv.charCodeAt(i)` on an unproven receiver into
                        // an inline `xor i32` over whatever that method
                        // returned, so a BigInt silently yields garbage instead
                        // of the spec's TypeError (the #7773 family: only a
                        // live guard is a proof, an inferred type is not).
                        //
                        // Lower through `lower_expr` instead. `expr/binary.rs`
                        // applies `is_provably_not_bigint` PER OPERAND, so a
                        // proven tree still gets the inline `xor i32`/`or i32`
                        // and an unproven one keeps the BigInt-aware
                        // `js_dynamic_bit*` helper. The trailing conversion is
                        // free: `x | 0` always lowers to `sitofp i32`, so
                        // instcombine folds `trunc(fptosi(sitofp(v)))` back to
                        // `v` — and that `sitofp` is exactly why `toint32_fast`
                        // (whose contract is a known-finite input) is the right
                        // conversion here.
                        let d = lower_expr(ctx, value)?;
                        ctx.block().toint32_fast(&d)
                    };
                    let unsigned_i32 = ctx.unsigned_i32_locals.contains(id);
                    let blk = ctx.block();
                    blk.store(I32, &v_i32, &i32_slot);
                    let v_dbl = if unsigned_i32 {
                        blk.uitofp(I32, &v_i32, DOUBLE)
                    } else {
                        blk.sitofp(I32, &v_i32, DOUBLE)
                    };
                    // Repsel Phase 1: a canonical-i32 local has no double slot
                    // to mirror (the `ctx.locals` lookup below misses) and its
                    // shadow slot is never bound, so no clear is needed — the
                    // materialized `v_dbl` above only serves as the assignment
                    // expression's value (DCE'd when discarded).
                    let is_canonical = ctx.local_slot_reps.contains_key(id);
                    if let Some(slot) = ctx.locals.get(id).cloned() {
                        ctx.block().store(DOUBLE, &v_dbl, &slot);
                    } else if let Some(global_name) = ctx.module_globals.get(id).cloned() {
                        let g_ref = format!("@{}", global_name);
                        // GC_STORE_AUDIT(ROOT): module global slot is registered as a mutable GC root.
                        emit_root_nanbox_store_for_expr(ctx, &v_dbl, &g_ref, value);
                    }
                    if !is_canonical {
                        if let Some(slot_idx) = ctx.shadow_slot_map.get(id).copied() {
                            emit_shadow_slot_clear(ctx, slot_idx);
                        }
                    }
                    super::record_native_arena_owner_assignment(ctx, *id, value.as_ref());
                    super::record_int_facts_for_local_set(ctx, *id, value);
                    return Ok(v_dbl);
                }
            }

            let v = lower_expr(ctx, value)?;
            bind_lowered_value_to_local(ctx, *id, &v, value)?;
            Ok(v)
        }

        // `i++` / `++i` / `i--` / `--i`. Postfix returns the OLD value,
        // prefix returns the NEW value. Closure captures, locals, then
        // module globals.
        Expr::Update { id, op, prefix } if crate::scope_env::int_cell::is_int_cell(ctx, *id) => {
            // R-INT-CELL: an i32 step, before every capture arm.
            crate::scope_env::int_cell::lower_update(ctx, *id, op, *prefix)
        }
        Expr::Update { id, op, prefix } => {
            super::invalidate_local_write_facts(ctx, *id);
            // INT64D: one integer step in the i64 slot (`int64_local`).
            if let Some(v) = super::int64_local::lower_update(ctx, *id, *op, *prefix) {
                super::record_int_facts_for_update(ctx, *id, *op);
                return Ok(v);
            }
            // Spec ToNumeric: `x++`/`++x` coerce the operand (ToNumber on
            // bool/null/string/object-with-valueOf, or BigInt passthrough)
            // before the add/sub, and the *returned* value (postfix) is the
            // coerced numeric, not the original boxed operand. Statically-
            // integer loop counters already hold a real f64 and skip the call
            // to keep the hot path a single `fadd`. The slow path routes
            // through `js_to_numeric`/`js_numeric_step` so a BigInt operand
            // stays a BigInt (`let i = 10n; i++` → `11n`, not the Number `11`
            // which would make a later `i + 87n` throw a mixed-type
            // TypeError; test262 BigInt/prototype/toString/a-z).
            //
            // #8105's number-by-construction fact retires both calls for a
            // reassigned NON-integer counter too (`for (let j = a.length - 1;
            // j >= 0; j--)` — `j`'s init is not an Integer literal, so the
            // integer fact never admits it). The fact is already trusted for a
            // strictly harder claim (a bare `load double` with no value
            // check), and for a value that IS a Number both calls are the
            // identity this inline arm computes: `js_to_numeric` routes a
            // non-BigInt through `js_number_coerce` (identity on a Number) and
            // `js_numeric_step`'s non-BigInt arm is exactly `numeric ± 1.0`.
            // Boxed and captured locals are never in that set. A boxed or
            // captured binding the facts prove Number (R-NUM-CELL,
            // `ctx.facts_number_cells`) skips both calls the same way, in
            // every capture arm below, and its store takes no write barrier:
            // the dropped and the stored word are both Numbers.
            let number_cell = ctx.facts_number_cells.contains(id);
            let needs_numeric_coerce = !ctx.integer_locals.contains(id)
                && !ctx.unsigned_i32_locals.contains(id)
                && !number_cell
                && !crate::type_analysis::local_is_number(ctx, *id);
            let is_increment_arg = match op {
                UpdateOp::Increment => "1",
                UpdateOp::Decrement => "0",
            };
            let coerce_old = |blk: &mut crate::block::LlBlock, raw: &str| -> String {
                if needs_numeric_coerce {
                    blk.call(DOUBLE, "js_to_numeric", &[(DOUBLE, raw)])
                } else {
                    raw.to_string()
                }
            };
            // A postfix value that is used is held in a root across the step.
            let keep_old = !*prefix && !value_discarded;
            let step_update = |ctx: &mut FnCtx<'_>, old_num: &str| -> (String, String) {
                if needs_numeric_coerce {
                    super::scalar_slot_root::numeric_step_keeping_old(
                        ctx,
                        old_num,
                        is_increment_arg,
                        keep_old,
                    )
                } else {
                    let old_num = if number_cell {
                        // The read is where the cell proof is consumed.
                        crate::codegen::facts_number_locals::accept_cell_value(ctx, *id, old_num);
                        crate::codegen::facts_number_locals::cell_to_number(ctx, *id, old_num)
                    } else {
                        old_num.to_string()
                    };
                    let new = match op {
                        UpdateOp::Increment => ctx.block().fadd(&old_num, "1.0"),
                        UpdateOp::Decrement => ctx.block().fsub(&old_num, "1.0"),
                    };
                    (old_num, new)
                }
            };
            // Closure capture path: runtime get + add/sub + runtime set.
            if let Some(&capture_idx) = ctx.closure_captures.get(id) {
                let idx_str = capture_idx.to_string();
                // Boxed captured var: deref box bits, modify, store back.
                //
                // Cells move with the GC heap. Reload captures after calls
                // that can invoke user coercion before publishing the update.
                if ctx.boxed_vars.contains(id) {
                    if let Some(capture) = ctx.trusted_box_capture_ptrs.get(id).cloned() {
                        let old_bits = load_trusted_box_capture_bits(ctx, *id, &capture);
                        let old = ctx.block().bitcast_i64_to_double(&old_bits);
                        if needs_numeric_coerce && ctx.versioned_loop_deopt_context.is_some() {
                            let is_number = crate::stmt::emit_js_value_is_number(ctx, &old);
                            let fast_idx = ctx.new_block("versioned_update.number");
                            let slow_idx = ctx.new_block("versioned_update.tonumeric");
                            let merge_idx = ctx.new_block("versioned_update.merge");
                            let fast_label = ctx.block_label(fast_idx);
                            let slow_label = ctx.block_label(slow_idx);
                            let merge_label = ctx.block_label(merge_idx);
                            ctx.block().cond_br(&is_number, &fast_label, &slow_label);

                            ctx.current_block = fast_idx;
                            let fast_new = match op {
                                UpdateOp::Increment => ctx.block().fadd(&old, "1.0"),
                                UpdateOp::Decrement => ctx.block().fsub(&old, "1.0"),
                            };
                            let fast_new_bits = ctx.block().bitcast_double_to_i64(&fast_new);
                            ctx.block().store(I64, &fast_new_bits, &capture.ptr);
                            let fast_end = ctx.block().label.clone();
                            ctx.block().br(&merge_label);

                            ctx.current_block = slow_idx;
                            // ToNumeric can invoke user code and collect. Mark
                            // the exact resume index before it becomes
                            // observable; the caller exits after this update
                            // and resumes the guarded loop at the next entity.
                            crate::expr::emit_versioned_loop_callback_deopt(ctx);
                            let slow_old = coerce_old(ctx.block(), &old);
                            let (slow_old, slow_new) = step_update(ctx, &slow_old);
                            let slow_new_bits = ctx.block().bitcast_double_to_i64(&slow_new);
                            // The cold arm's old word was no Number: it may be a pointer.
                            store_captured_cell(ctx, &capture, &slow_new_bits);
                            let slow_end = ctx.block().label.clone();
                            ctx.block().br(&merge_label);

                            ctx.current_block = merge_idx;
                            return Ok(ctx.block().phi(
                                DOUBLE,
                                &[
                                    (if *prefix { &fast_new } else { &old }, &fast_end),
                                    (if *prefix { &slow_new } else { &slow_old }, &slow_end),
                                ],
                            ));
                        }
                        let old = coerce_old(ctx.block(), &old);
                        let (old, new) = step_update(ctx, &old);
                        if number_cell {
                            // A Number replaces a Number: a load, an add and
                            // a store, kept in the double domain.
                            ctx.block().store(DOUBLE, &new, &capture.ptr);
                            return Ok(if *prefix { new } else { old });
                        }
                        let new_bits = ctx.block().bitcast_double_to_i64(&new);
                        // `++`/`--` on a BigInt yields a heap pointer via
                        // js_numeric_step, and the old word may be one.
                        store_captured_cell(ctx, &capture, &new_bits);
                        return Ok(if *prefix { new } else { old });
                    }
                    if let Some((slot, base)) = crate::scope_env::access::load_base(ctx, *id)? {
                        let old_bits = crate::scope_env::access::read_bits(ctx, *id, slot, &base);
                        let blk = ctx.block();
                        let old = blk.bitcast_i64_to_double(&old_bits);
                        let old = coerce_old(blk, &old);
                        let (old, new) = step_update(ctx, &old);
                        let new_bits = ctx.block().bitcast_double_to_i64(&new);
                        // The coercion can collect: reload the base.
                        let (slot, base) = crate::scope_env::access::load_base(ctx, *id)?
                            .expect("scoped base reloads");
                        crate::scope_env::access::write_cell_bits(ctx, *id, slot, &base, &new_bits);
                        return Ok(if *prefix { new } else { old });
                    }
                    let closure_ptr =
                        super::current_closure_ptr_value(ctx, "captured boxed local update")?;
                    let blk = ctx.block();
                    let box_ptr = blk.call(
                        I64,
                        "js_closure_get_capture_bits",
                        &[(I64, &closure_ptr), (I32, &idx_str)],
                    );
                    let box_ptr = ctx
                        .block()
                        .and(I64, &box_ptr, crate::nanbox::POINTER_MASK_I64);
                    let old_bits = emit_box_read(ctx, *id, &box_ptr, ctx.trusted_box_captures);
                    let blk = ctx.block();
                    let old = blk.bitcast_i64_to_double(&old_bits);
                    let old = coerce_old(blk, &old);
                    let (old, new) = step_update(ctx, &old);
                    let blk = ctx.block();
                    let new_bits = blk.bitcast_double_to_i64(&new);
                    let closure_ptr =
                        super::current_closure_ptr_value(ctx, "boxed update after coercion")?;
                    let box_ptr = ctx.block().call(
                        I64,
                        "js_closure_get_capture_bits",
                        &[(I64, &closure_ptr), (I32, &idx_str)],
                    );
                    let box_ptr = ctx
                        .block()
                        .and(I64, &box_ptr, crate::nanbox::POINTER_MASK_I64);
                    // The checked setter logs the dropped word before its
                    // store (SATB) and barriers the box. A trusted body never
                    // reaches here: its every boxed capture is cached at entry.
                    ctx.block()
                        .call_void("js_box_set_bits", &[(I64, &box_ptr), (I64, &new_bits)]);
                    return Ok(if *prefix { new } else { old });
                }
                anyhow::ensure!(
                    !super::resume_locals::managed(ctx, *id),
                    "resume-local control updated outside its native contract"
                );
                let closure_ptr = super::current_closure_ptr_value(ctx, "captured local update")?;
                let old_bits = if ctx.fixed_generator_state {
                    load_closure_capture_bits_inline(ctx, &closure_ptr, capture_idx)
                } else {
                    ctx.block().call(
                        I64,
                        "js_closure_get_capture_bits",
                        &[(I64, &closure_ptr), (I32, &idx_str)],
                    )
                };
                let old = ctx.block().bitcast_i64_to_double(&old_bits);
                let blk = ctx.block();
                let old = coerce_old(blk, &old);
                let (old, new) = step_update(ctx, &old);
                let new_bits = ctx.block().bitcast_double_to_i64(&new);
                // #7055: `coerce_old` emits `js_to_numeric`, which runs a user
                // `valueOf` — arbitrary JS, including allocating loops that
                // reach a `js_gc_loop_safepoint` and relocate this very
                // closure. `js_closure_set_capture_bits` does NOT validate its
                // pointer (unlike `js_closure_get_capture_bits`, which bounds-
                // checks and returns 0), so writing through a pre-coercion
                // `closure_ptr` would store into whatever the mutator has since
                // put at that recycled from-space address. Re-read the rooted
                // slot after the coercion; the collector has rewritten it.
                // Only the coercing path pays the reload — a statically
                // integer-typed counter emits no call in between.
                let closure_ptr = if needs_numeric_coerce {
                    super::current_closure_ptr_value(ctx, "captured local update")?
                } else {
                    closure_ptr
                };
                if ctx.fixed_generator_state {
                    store_generator_state_slot(ctx, &closure_ptr, capture_idx, &new, false)?;
                } else {
                    ctx.block().call_void(
                        "js_closure_set_capture_bits",
                        &[(I64, &closure_ptr), (I32, &idx_str), (I64, &new_bits)],
                    );
                }
                // The runtime capture setter owns the precise slot barrier.
                return Ok(if *prefix { new } else { old });
            }
            // Boxed enclosing-scope var: load slot (box ptr), deref,
            // increment, box_set_bits. Skip for module globals (they
            // have their own shared storage).
            if ctx.boxed_vars.contains(id) && !ctx.module_globals.contains_key(id) {
                if let Some((slot, base)) = crate::scope_env::access::load_base(ctx, *id)? {
                    let old_bits = crate::scope_env::access::read_bits(ctx, *id, slot, &base);
                    let blk = ctx.block();
                    let old = blk.bitcast_i64_to_double(&old_bits);
                    let old = coerce_old(blk, &old);
                    let (old, new) = step_update(ctx, &old);
                    let blk = ctx.block();
                    let new_bits = blk.bitcast_double_to_i64(&new);
                    // The coercion can collect: reload the base.
                    let (slot, base) = crate::scope_env::access::load_base(ctx, *id)?
                        .expect("scoped base reloads");
                    crate::scope_env::access::write_cell_bits(ctx, *id, slot, &base, &new_bits);
                    return Ok(if *prefix { new } else { old });
                }
                if let Some(slot) = ctx.locals.get(id).cloned() {
                    let blk = ctx.block();
                    let box_ptr = blk.load(I64, &slot);
                    let old_bits = emit_box_read(ctx, *id, &box_ptr, false);
                    let blk = ctx.block();
                    let old = blk.bitcast_i64_to_double(&old_bits);
                    let old = coerce_old(blk, &old);
                    let (old, new) = step_update(ctx, &old);
                    let blk = ctx.block();
                    let new_bits = blk.bitcast_double_to_i64(&new);
                    let box_ptr = blk.load(I64, &slot);
                    blk.call_void("js_box_set_bits", &[(I64, &box_ptr), (I64, &new_bits)]);
                    // js_box_set_bits owns the precise cell barrier.
                    return Ok(if *prefix { new } else { old });
                }
            }
            // Unboxed Number scopes redirect every read and write to this
            // F64 slot. Updating the tagged slot instead leaves the induction
            // value unchanged and makes the guarded loop repeat forever.
            let increment = matches!(op, UpdateOp::Increment);
            if let Some(slot) = ctx.numeric_accumulator_f64_slots.get(id).cloned() {
                let blk = ctx.block();
                let old = blk.load(DOUBLE, &slot);
                let new = match op {
                    UpdateOp::Increment => blk.fadd(&old, "1.0"),
                    UpdateOp::Decrement => blk.fsub(&old, "1.0"),
                };
                // GC_STORE_AUDIT(STACK): this admitted Number slot has no heap edge.
                blk.store(DOUBLE, &new, &slot);
                crate::codegen::facts_int32_locals::witness_update(ctx, *id, &old, increment);
                super::record_int_facts_for_update(ctx, *id, *op);
                return Ok(if *prefix { new } else { old });
            }
            // Repsel Phase 1: canonical-i32 local — the whole update happens
            // in the i32 slot (`load` / `add ±1` / `store`), which post-`-O3`
            // promotes to a clean `phi i32` induction variable. The boxed
            // double views exist only as the expression's value; LLVM DCEs
            // them when the update is a statement. `++`/`--` on an unsigned
            // (`>>> 0`-written) local never qualifies for a slot (the
            // collector disqualifies Update writes), so the rep here is
            // always `I32` — materialize with `sitofp`.
            if let Some((i32_slot, _rep)) = crate::expr::canonical_local_i32_slot(ctx, *id) {
                let blk = ctx.block();
                let old_i32 = blk.load(I32, &i32_slot);
                let delta = match op {
                    UpdateOp::Increment => "1",
                    UpdateOp::Decrement => "-1",
                };
                let new_i32 = blk.add(I32, &old_i32, delta);
                blk.store(I32, &new_i32, &i32_slot);
                let old = blk.sitofp(I32, &old_i32, DOUBLE);
                let new = blk.sitofp(I32, &new_i32, DOUBLE);
                crate::codegen::facts_int32_locals::witness_update(ctx, *id, &old, increment);
                super::record_int_facts_for_update(ctx, *id, *op);
                return Ok(if *prefix { new } else { old });
            }
            // Packed-clone integer accumulator: touch ONLY the i32 slot —
            // the double slot stays stale until the clone exits re-sync it
            // (see `deferred_integer_update_accumulators`). The returned
            // value materializes via `sitofp` for the rare expression
            // position; in statement position it is DCE'd.
            if ctx.deferred_integer_update_accumulators.contains(id) {
                if let Some(i32_slot) = ctx.i32_counter_slots.get(id).cloned() {
                    let (old_i32, new_i32) = {
                        let blk = ctx.block();
                        let old_i32 = blk.load(I32, &i32_slot);
                        let delta = match op {
                            UpdateOp::Increment => "1",
                            UpdateOp::Decrement => "-1",
                        };
                        let new_i32 = blk.add(I32, &old_i32, delta);
                        blk.store(I32, &new_i32, &i32_slot);
                        (old_i32, new_i32)
                    };
                    if crate::codegen::facts_int32_locals::checked(ctx, *id) {
                        let old = ctx.block().sitofp(I32, &old_i32, DOUBLE);
                        crate::codegen::facts_int32_locals::witness_update(
                            ctx, *id, &old, increment,
                        );
                    }
                    super::record_int_facts_for_update(ctx, *id, *op);
                    let ret_i32 = if *prefix { &new_i32 } else { &old_i32 };
                    return Ok(ctx.block().sitofp(I32, ret_i32, DOUBLE));
                }
            }
            let (storage, storage_is_root) = if let Some(slot) = ctx.locals.get(id).cloned() {
                (slot, false)
            } else if let Some(global_name) = ctx.module_globals.get(id).cloned() {
                (format!("@{}", global_name), true)
            } else {
                // Soft fallback: silently increment a throwaway value.
                return Ok(double_literal(0.0));
            };
            let raw_old = ctx.block().load(DOUBLE, &storage);
            let (old, new) = if needs_numeric_coerce {
                // A plain double already is its own ToNumeric, and its step is
                // `± 1.0`: decide that inline and keep `js_to_numeric` /
                // `js_numeric_step` (BigInt, int32 boxes, objects with
                // `valueOf`) for tagged values only. The fast result is a
                // double, so its root store needs no barrier.
                let plain = crate::codegen::emit_plain_number_test(ctx.block(), &raw_old);
                let fast_idx = ctx.new_block("update.num.fast");
                let slow_idx = ctx.new_cold_block("update.num.slow");
                let merge_idx = ctx.new_block("update.num.merge");
                let fast_label = ctx.block_label(fast_idx);
                let slow_label = ctx.block_label(slow_idx);
                let merge_label = ctx.block_label(merge_idx);
                ctx.block().cond_br(&plain, &fast_label, &slow_label);

                ctx.current_block = fast_idx;
                let fast_new = match op {
                    UpdateOp::Increment => ctx.block().fadd(&raw_old, "1.0"),
                    UpdateOp::Decrement => ctx.block().fsub(&raw_old, "1.0"),
                };
                // GC_STORE_AUDIT(ROOT): a plain double in a registered mutable
                // root (or a function-local alloca) never needs shading.
                ctx.block().store(DOUBLE, &fast_new, &storage);
                let fast_end = ctx.block().label.clone();
                ctx.block().br(&merge_label);

                ctx.current_block = slow_idx;
                let slow_old = coerce_old(ctx.block(), &raw_old);
                let (slow_old, slow_new) = step_update(ctx, &slow_old);
                if storage_is_root {
                    emit_gated_root_nanbox_store(ctx, &slow_new, &storage);
                } else {
                    // GC_STORE_AUDIT(STACK): update writes a function-local
                    // alloca; module globals use the root helper.
                    ctx.block().store(DOUBLE, &slow_new, &storage);
                }
                let slow_end = ctx.block().label.clone();
                ctx.block().br(&merge_label);

                ctx.current_block = merge_idx;
                let old = ctx
                    .block()
                    .phi(DOUBLE, &[(&raw_old, &fast_end), (&slow_old, &slow_end)]);
                let new = ctx
                    .block()
                    .phi(DOUBLE, &[(&fast_new, &fast_end), (&slow_new, &slow_end)]);
                (old, new)
            } else {
                let (_, new) = step_update(ctx, &raw_old);
                let blk = ctx.block();
                if storage_is_root {
                    // Module globals are registered mutable GC roots and route
                    // through the root helper; the raw store below is stack-only.
                    emit_root_nanbox_store_on_block(blk, &new, &storage);
                } else {
                    // GC_STORE_AUDIT(STACK): update writes a function-local alloca;
                    // module globals use the root helper.
                    blk.store(DOUBLE, &new, &storage);
                }
                (raw_old, new)
            };
            // Keep the parallel i32 counter slot in sync (if active).
            // This costs one `add i32, 1` per iteration but saves a
            // `fptosi double → i32` on every IndexGet/IndexSet use.
            if let Some(i32_slot) = ctx.i32_counter_slots.get(id).cloned() {
                let blk = ctx.block();
                let old_i32 = blk.load(I32, &i32_slot);
                let delta = match op {
                    UpdateOp::Increment => "1",
                    UpdateOp::Decrement => "-1",
                };
                let new_i32 = blk.add(I32, &old_i32, delta);
                blk.store(I32, &new_i32, &i32_slot);
            }
            if !storage_is_root {
                crate::codegen::facts_int32_locals::witness_update(ctx, *id, &old, increment);
            }
            super::record_int_facts_for_update(ctx, *id, *op);
            Ok(if *prefix { new } else { old })
        }

        // `Date.now()` — special HIR variant that lowers to a single FFI
        // call returning a `double` (milliseconds since UNIX epoch as
        // produced by `js_date_now` in `perry-runtime/src/date.rs`).
        Expr::DateNow => Ok(ctx.block().call(DOUBLE, "js_date_now", &[])),
        // #7760: emitted once at the entry of a `for…of` over a proven array
        // to choose between the index loop and the lazy iterator-protocol
        // loop. With no program write able to reach an iteration member it is
        // the constant `false`; otherwise one read of `%Array.prototype%`'s
        // fixed `Symbol.iterator` slot, PER LOOP, never per iteration.
        Expr::ArrayIterationPatched => {
            let facts = super::array_iteration_facts(&ctx.wpfacts);
            if facts == 0 {
                return Ok(double_literal(f64::from_bits(crate::nanbox::TAG_FALSE)));
            }
            let blk = ctx.block();
            let needs = blk.call(
                crate::types::I32,
                "js_array_record_literal_needs_iterator",
                &[(crate::types::I32, &facts.to_string())],
            );
            Ok(super::i32_bool_to_nanbox(blk, &needs))
        }

        // -------- Arithmetic --------
        // String concatenation (Phase B): if Add receives operands where
        // either side is statically a string, route through string concat.
        // - both strings → `lower_string_concat` (inline bitcast+and unbox)
        // - one string + one non-string → `lower_string_coerce_concat`
        //   (the non-string side passes through `js_jsvalue_to_string`
        //   which dispatches on the NaN tag at runtime)
        _ => unreachable!("expr/mod.rs dispatched a variant not handled by this submodule"),
    }
}

/// The `typeof` answer for operand shapes whose runtime value representation
/// collides with a different tag (#574, #623, #1343, #1380, #915). `None`
/// means the generic lowering applies: the operand's value classified at
/// runtime. The literal-comparison lowering in `expr::compare` shares this
/// decision so its integer-tag route can never disagree with `typeof`.
pub(crate) fn typeof_compile_time_answer(ctx: &FnCtx<'_>, operand: &Expr) -> Option<&'static str> {
    match operand {
        Expr::ExternFuncRef { name, .. } if ctx.namespace_imports.contains(name) => Some("object"),
        Expr::ExternFuncRef { name, .. } if ctx.class_ids.contains_key(name) => Some("function"),
        Expr::ClassRef(_) => Some("function"),
        Expr::NativeMethodCall {
            module,
            class_name: None,
            object: Some(_),
            method,
            ..
        } if module == "Headers" && is_headers_method_name(method) => Some("function"),
        // Issue #623: native-module default-imports (`import process
        // from "node:process"`) lower as `NativeModuleRef`, which the
        // codegen represents as a `0.0` stub double. `js_value_typeof`
        // reads it as a number; per spec native-module bindings are
        // objects.
        Expr::NativeModuleRef(_) => Some("object"),
        // Issue #623: bare `typeof globalThis` — perry models the
        // global object as `GlobalGet(0)` lowering to `0.0`, same
        // misclassification.
        Expr::GlobalGet(_) => Some("object"),
        Expr::PropertyGet {
            object, property, ..
        } => {
            // #1380: `typeof set.has` / `typeof map.get` → "function".
            // Set/Map methods aren't materialized as real function
            // objects — a bare `set.has` read returns the (absent)
            // data property, so `js_value_typeof` would report
            // "undefined". The receiver type is known here via
            // `is_set_expr`/`is_map_expr` (the same routing that makes
            // `set.size` resolve to a number), so fold known method
            // names to "function". Covers
            // `process.allowedNodeEnvironmentFlags` (lowered to a Set)
            // whose `.has`/`.size` callers feature-detect with typeof.
            if (is_set_expr(ctx, object) && is_set_method_name(property))
                || (is_map_expr(ctx, object) && is_map_method_name(property))
            {
                Some("function")
            } else if is_headers_instance_method(ctx, object, property) {
                Some("function")
            } else if is_classic_stream_instance_method(ctx, object, property) {
                Some("function")
            } else if let Expr::ExternFuncRef { name, .. } = object.as_ref() {
                if ctx.namespace_imports.contains(name)
                    && ctx
                        .class_ids
                        .contains_key(&crate::namespace_member_class_key(name, property))
                {
                    Some("function")
                } else {
                    None
                }
            } else if let Expr::NativeModuleRef(module) = object.as_ref() {
                // #1343: `typeof <nativeModule>.<member>` (e.g.
                // `typeof crypto.randomBytes`, `typeof process.cwd`).
                // A method is only addressable through the call-
                // dispatch arms, so reading it as a plain value yields
                // the module's `0.0` stub and `js_value_typeof` reports
                // "undefined"/"number". Short-circuit only methods and
                // exported classes to "function". Properties fall
                // through (`None`): their value is materialized for
                // real, so the generic typeof already reports the right
                // primitive/object kind (`process.pid` → "number",
                // `os.EOL` → "string", `crypto.constants` → "object").
                if ctx.target_triple.contains("windows")
                    && matches!(
                        module.as_str(),
                        "process" | "node:process" | "process.namespace" | "process.default"
                    )
                    && matches!(
                        property.as_str(),
                        "getuid"
                            | "geteuid"
                            | "getgid"
                            | "getegid"
                            | "getgroups"
                            | "setuid"
                            | "seteuid"
                            | "setgid"
                            | "setegid"
                            | "setgroups"
                            | "initgroups"
                    )
                {
                    None
                } else if matches!(module.as_str(), "fs" | "node:fs")
                    && matches!(property.as_str(), "lchmod" | "lchmodSync")
                    && !fs_lchmod_callable_on_target(ctx.target_triple)
                {
                    None
                } else {
                    match perry_api_manifest::module_has_symbol(module, property) {
                        Some(e)
                            if matches!(
                                e.kind,
                                perry_api_manifest::ApiKind::Method { .. }
                                    | perry_api_manifest::ApiKind::Class
                            ) =>
                        {
                            Some("function")
                        }
                        _ => None,
                    }
                }
            } else {
                // A class static method is an own property of the class
                // function object (charter step 3f): the generic read returns
                // its current value, so `typeof C.m` after `delete C.m` or
                // `C.m = 5` must come from that read, never from the
                // declaration list.
                None
            }
        }
        _ => None,
    }
}

/// The facts `LocalSet(id, value)` records for a write whose value a birth
/// table already stored in the binding's scope slot (`closure_births`).
pub(crate) fn note_born_local_write(ctx: &mut FnCtx<'_>, id: u32, value: &Expr) {
    super::invalidate_local_write_facts(ctx, id);
    super::record_local_value_alias_for_write(ctx, id, value);
    crate::codegen::arguments::note_arguments_assignment(ctx, id);
}

/// Bind an already-lowered value to a local — every obligation a
/// `LocalSet` discharges after its initialiser has been lowered: the alias
/// addref, closure captures and boxed cells, the canonical-i32 slot, the
/// plain-slot store with its shadow-frame mirror and i32 mirror, module
/// globals, the arena owner, buffer views and int facts.
///
/// `id = v` for a value lowering holds already (a value record lane,
/// `codegen::record_sig`): the write obligations of the `LocalSet` arm, then
/// the one binding. `hint` is the expression the boxed program assigns.
pub(crate) fn bind_local(ctx: &mut FnCtx<'_>, id: u32, v: &str, hint: &Expr) -> Result<()> {
    super::invalidate_local_write_facts(ctx, id);
    super::record_local_value_alias_for_write(ctx, id, hint);
    bind_lowered_value_to_local(ctx, id, v, hint)
}

/// Extracted from `Expr::LocalSet`'s arm VERBATIM (#10946 follow-up) so that
/// a caller holding a value it did not lower through `lower_expr` — a
/// region's fast arm, which loads the slot directly — binds it through the
/// SAME code as the generic arm beside it, instead of a bare store that has
/// to remember each obligation separately. A skipped addref here is a
/// use-after-free that no fixture reliably catches, so the guarantee wanted
/// is structural: there is ONE place where a value becomes a local.
///
/// `value` is the initialiser expression, used only for the hints the
/// obligations are keyed on (is this an alias, a buffer allocation, an
/// integer fact); it is NOT lowered here — the caller has already done that
/// and passes the result as `v`.
pub(crate) fn bind_lowered_value_to_local(
    ctx: &mut FnCtx<'_>,
    id: u32,
    v: &str,
    value: &Expr,
) -> Result<()> {
    // R-INT-CELL: before every capture arm (the trusted-capture arm included).
    if crate::scope_env::int_cell::is_int_cell(ctx, id) {
        return crate::scope_env::int_cell::bind_double(ctx, id, v, value);
    }
    let v = &crate::codegen::facts_number_locals::accept_let_value(ctx, id, value, v.to_string());
    // R-NUM-CELL: a store into a Number cell consumes the proof (the HIR's
    // `undefined` release of a destructuring temp is not a value; see
    // `accept_let_value`).
    if ctx.facts_number_cells.contains(&id) && !matches!(value, Expr::Undefined) {
        crate::codegen::facts_number_locals::accept_cell_value(ctx, id, v);
    }
    crate::codegen::arguments::note_arguments_assignment(ctx, id);
    if crate::array_record_stack::write_local(ctx, id, v, value) {
        return Ok(());
    }
    // Closure captures first (write through the runtime), then
    // locals, then module globals.
    if let Some(&capture_idx) = ctx.closure_captures.get(&id) {
        let idx_str = capture_idx.to_string();
        // Boxed captured var: read the box pointer from the
        // capture slot, then js_box_set_bits to update the shared
        // cell. Do NOT overwrite the capture slot — it holds
        // the box pointer, not the value.
        if ctx.boxed_vars.contains(&id) {
            if let Some(capture) = ctx.trusted_box_capture_ptrs.get(&id).cloned() {
                if ctx.facts_number_cells.contains(&id) {
                    // R-NUM-CELL: a Number replaces a Number; no barrier, nothing dropped to log.
                    ctx.block().store(DOUBLE, v, &capture.ptr);
                } else {
                    let v_bits = ctx.block().bitcast_double_to_i64(v);
                    store_captured_cell(ctx, &capture, &v_bits);
                }
            } else if crate::scope_env::access::slot(ctx, id).is_some() {
                let v_bits = ctx.block().bitcast_double_to_i64(v);
                crate::scope_env::access::write_scoped(ctx, id, &v_bits)?;
            } else {
                let closure_ptr =
                    super::current_closure_ptr_value(ctx, "captured boxed local set")?;
                let blk = ctx.block();
                let box_ptr = blk.call(
                    I64,
                    "js_closure_get_capture_bits",
                    &[(I64, &closure_ptr), (I32, &idx_str)],
                );
                let box_ptr = blk.and(I64, &box_ptr, crate::nanbox::POINTER_MASK_I64);
                let v_bits = blk.bitcast_double_to_i64(v);
                // The checked setter logs the dropped word before its store
                // (SATB) and barriers the box. A trusted body never reaches
                // here: its every boxed capture is cached at entry.
                blk.call_void("js_box_set_bits", &[(I64, &box_ptr), (I64, &v_bits)]);
            }
        } else {
            if super::resume_locals::write_value(ctx, id, v) {
                return Ok(());
            }
            let closure_ptr = super::current_closure_ptr_value(ctx, "captured local set")?;
            let v_bits = ctx.block().bitcast_double_to_i64(v);
            if ctx.fixed_generator_state {
                let pointer_free =
                    super::helpers::expr_produces_non_pointer_bits_by_construction(ctx, value);
                store_generator_state_slot(ctx, &closure_ptr, capture_idx, v, pointer_free)?;
            } else {
                ctx.block().call_void(
                    "js_closure_set_capture_bits",
                    &[(I64, &closure_ptr), (I32, &idx_str), (I64, &v_bits)],
                );
            }
            // The runtime capture setter owns the precise slot barrier.
        }
    } else if ctx.boxed_vars.contains(&id) && !ctx.module_globals.contains_key(&id) {
        // Box path — only for non-global locals. Module globals
        // have their own shared storage and don't need boxing.
        // Without the !module_globals guard, closures that
        // modify a module-level variable would silently skip
        // the store (ctx.locals doesn't have the global's slot).
        let v_bits = ctx.block().bitcast_double_to_i64(v);
        if crate::scope_env::access::slot(ctx, id).is_some() {
            crate::scope_env::access::write_scoped(ctx, id, &v_bits)?;
        } else if let Some(slot) = ctx.locals.get(&id).cloned() {
            let blk = ctx.block();
            let box_ptr = blk.load(I64, &slot);
            blk.call_void("js_box_set_bits", &[(I64, &box_ptr), (I64, &v_bits)]);
            // js_box_set_bits owns the precise cell barrier.
        }
    } else if crate::expr::store_canonical_local_from_double(ctx, id, v, Some(value)) {
        // Repsel Phase 1: canonical-i32 local — the NaN-safe helper
        // stored the value into the (only) i32 slot. No double store,
        // no shadow-frame traffic (the slot is never bound: the value
        // is a number, never a pointer).
    } else if let Some(slot) = ctx.locals.get(&id).cloned() {
        ctx.block().store(DOUBLE, v, &slot);
        // Gen-GC Phase A sub-phase 3b: mirror pointer-typed
        // writes into the shadow frame. See stmt.rs::Let
        // for the allocation-site mirror; LocalSet is the
        // reassignment-site mirror.
        emit_shadow_slot_update_for_expr(ctx, id, v, value);
        // Mirror to the parallel i32 slot allocated for int32-stable
        // locals (issue #48). Without this, the i32 slot would go
        // stale on every `sum = (sum + i) | 0` write.
        // Use fptosi→i64 + trunc→i32 to safely handle unsigned values
        // (e.g. xorshift state `s = ... >>> 0` where double > INT32_MAX).
        if let Some(i32_slot) = ctx.i32_counter_slots.get(&id).cloned() {
            // INTSUM1: the exact i64 a `sitofp` double was made from.
            let v_i32 = if let Some(k) = super::exact_sum::source_of(ctx, v) {
                ctx.block().trunc(crate::types::I64, &k, I32)
            } else if ctx.native_facts.int_valued_ta_locals().contains(&id)
                && !super::is_known_i32_range(ctx, value)
            {
                // A write of such a local may be an out-of-bounds element
                // read (`undefined`), whose `fptosi` is poison: the slot takes
                // ToInt32 of it, as the declaration's store does
                // (`stmt::let_stmt`). A declaration lowered again in a loop
                // copy (`stmt::loops::nopoll_clone`) arrives here.
                ctx.toint32_wrap(v)
            } else {
                let v_i64 = ctx.block().fptosi(DOUBLE, v, crate::types::I64);
                ctx.block().trunc(crate::types::I64, &v_i64, I32)
            };
            ctx.block().store(I32, &v_i32, &i32_slot);
        }
    } else if let Some(global_name) = ctx.module_globals.get(&id).cloned() {
        let g_ref = format!("@{}", global_name);
        // GC_STORE_AUDIT(ROOT): module global slot is registered as a mutable GC root.
        emit_root_nanbox_store_for_expr(ctx, v, &g_ref, value);
    }
    super::record_native_arena_owner_assignment(ctx, id, value);
    if ctx.receiver_descriptors.contains_buffer_view(id)
        || matches!(
            value,
            Expr::BufferAlloc { .. } | Expr::BufferAllocUnsafe(_) | Expr::Uint8ArrayNew(_)
        )
    {
        super::update_buffer_view_for_assignment(ctx, id, value, v);
    }
    super::record_int_facts_for_local_set(ctx, id, value);
    // Soft fallback: drop the store on the floor for missing
    // locals. See LocalGet for the rationale.
    Ok(())
}

/// The operand of `typeof` when it is a bare global name the runtime may
/// install (`PropertyGet { GlobalGet, name }`): an optional read that never
/// throws. `typeof` of an unresolvable reference is "undefined" (ECMA-262
/// 13.5.3.1 step 2.a), so the fused `typeof x === "..."` compare lowers the
/// operand through this too.
pub(crate) fn lower_typeof_global_operand(
    ctx: &mut FnCtx<'_>,
    operand: &Expr,
) -> Result<Option<String>> {
    let Expr::PropertyGet {
        object, property, ..
    } = operand
    else {
        return Ok(None);
    };
    if !(matches!(object.as_ref(), Expr::GlobalGet(_))
        && super::is_global_this_builtin_name(property))
    {
        return Ok(None);
    }
    super::property_get::globalget::emit_global_value_installs(ctx, property);
    super::property_get::globalget::lower_optional_global_read(ctx, property).map(Some)
}
