//! Call, new, and native method call lowering.
//!
//! Contains `lower_call`, `lower_new`, and `lower_native_method_call`.

use anyhow::{Result, bail};
use perry_hir::Expr;

use crate::expr::{FnCtx, variant_name};

// Tier 1.3 (v0.5.332): the perry/ui, perry/ui-instance, perry/system,
// perry/i18n dispatch tables moved to `perry_dispatch` so the JS and
// WASM backends can derive their (TS-name → runtime-symbol) mapping
// from the same source of truth. Local aliases below preserve the
// pre-refactor type names used throughout this file.

// Tier 2.2 (v0.5.333-339): incremental extraction of `lower_call.rs`
// helpers into focused sub-modules. Same pattern as Tier 2.1's
// compile.rs split.
//
// - `ui_styling.rs` (v0.5.333): inline `style: { ... }` destructure
//   family (apply_inline_style + 7 internal helpers, ~510 LOC).
// - `builtin.rs` (v0.5.339): `lower_builtin_new` — built-in `new C()`
//   constructor dispatch (~399 LOC).
// - `native.rs` (v0.5.340): `lower_native_method_call` — the 805-LOC
//   dispatcher for `obj.method(args)` against native modules
//   (mysql2, pg, redis, mongo, ws, fastify, fetch, perry/ui,
//   perry/system, perry/i18n, perry/plugin, AbortController, …).
// - `extern_func.rs` / `func_ref.rs` / `namespace_call.rs` /
//   `property_get.rs` / `console_promise.rs` / `early_branches.rs`
//   / `ui_tables.rs` / `closure_analysis.rs` /
//   `native_module_dispatch.rs` (#1105 followup): per-branch
//   extraction of the original `lower_call.rs`'s 4.3k-LOC body so
//   every file in this directory stays under 2000 lines.
#[cfg(test)]
mod alloc_hot_tests;
mod atomics;
pub(crate) mod atomics_inline;
#[cfg(test)]
mod atomics_inline_tests;
pub(crate) mod birth_lanes;
#[cfg(test)]
mod birth_lanes_tests;
#[cfg(test)]
mod birth_target_tests;
pub(crate) mod buffer_intrinsic;
mod buffer_numeric;
#[cfg(test)]
mod buffer_numeric_tests;
mod builtin;
mod builtin_table_gate;
mod capture_writeback;
mod closure_analysis;
/// #10420: closure-value calls with more than 16 arguments compile and take
/// the array path; function-value wrappers keep every declared param.
#[cfg(test)]
mod closure_call_arity_tests;
pub(crate) mod console_promise;
pub(crate) mod field_read_call;
pub(crate) mod member_call;
#[cfg(test)]
mod nested_new_this_tests;
pub(crate) mod unborn_site;
mod using_call;
/// CALLFLOOR2: the keyed array-element arm and the coloured method site.
#[cfg(test)]
mod value_call_tests;
pub(crate) use console_promise::{
    call_naming_callee, emit_method_args_buffer, emit_native_method_str_dispatch,
    lower_split_method_call, try_lower_optional_method_call,
};
/// Rooting and evaluation-order coverage for the `console.*` arms slice 6
/// repaired (#7649) — see the module header for why these assert on IR.
#[cfg(test)]
mod console_rooting_tests;
/// A console call binds the intrinsic only at a facts-proven native site.
#[cfg(test)]
mod console_site_facts_tests;
#[cfg(test)]
mod ctor_prologue_store_tests;
mod ctor_prologue_stores;
/// #8648: what a standalone `<Class>_constructor` symbol RETURNS — see the
/// module header for why this can only be asserted on IR.
#[cfg(test)]
mod ctor_return_publish_tests;
pub(crate) mod dataview_intrinsic;
#[cfg(test)]
mod dataview_intrinsic_tests;
mod early_branches;
pub(crate) use early_branches::lower_computed_key_call;
mod extern_func;
mod extern_timers;
mod field_init;
mod func_ref;
pub(crate) mod imported_call;
pub(crate) mod index_split;
#[cfg(test)]
mod pipeline_call_tests;
mod proto_call;
#[cfg(test)]
mod proto_call_tests;
pub(crate) mod proven_call;
#[cfg(test)]
mod proven_call_tests;
/// #8770: an under-applied same-module direct call must pad the missing
/// trailing parameters with `TAG_UNDEFINED` (the cross-module arm always did).
#[cfg(test)]
mod underapply_pad_tests;
pub(crate) use func_ref::{
    guarded_call_return_proof, guarded_discriminant_branch_proofs, guarded_expr_proof,
    guarded_path_type,
};
pub(crate) mod direct_method_guard;
mod jsx;
pub(crate) mod lookup_first;
#[cfg(test)]
mod method_order_tests;
pub(crate) mod method_override;
mod method_shape_proof;
pub(crate) use direct_method_guard::emit_inline_direct_method_shape_guard;
#[cfg(test)]
mod args_sweep_tests;
#[cfg(test)]
mod conversion_window_tests;
#[cfg(test)]
mod named_import_install_tests;
mod namespace_call;
pub(crate) mod native;
#[cfg(test)]
mod native_abi_tests;
mod native_module_dispatch;
#[cfg(test)]
mod system_unknown_call_tests;
pub(crate) use early_branches::native_receiver_module;
pub(crate) use native_module_dispatch::native_lookup_runtime;
#[cfg(test)]
mod native_module_rooting_tests;
mod native_table;
mod new;
pub(crate) mod new_alloc;
mod new_builtin_arms;
#[cfg(test)]
mod new_builtin_shadow_tests;
mod new_ctor_args;
mod new_error_init;
mod new_helpers;
pub(crate) use new_helpers::{builtin_parent_name, emit_ctor_return_override};
#[cfg(test)]
mod class_birth_rep_tests;
#[cfg(test)]
mod new_imported_native_parent_tests;
mod omitted_native_params;
mod options;
mod private_method;
/// `pub(crate)` so `type_analysis` can reuse the exact receiver/method
/// predicates that decide whether a `PropertyGet` call takes the static
/// String lowering — a static type claim about such a call must be gated on
/// the same condition that routes it (#7592).
pub(crate) mod property_get;
mod scalar_method;
/// Rooting coverage for the two-argument timer arms slice 5 repaired — see the
/// module header for why the default build cannot fault on them.
#[cfg(test)]
mod timer_rooting_tests;
#[cfg(test)]
mod typed_shape_bake_tests;
/// #7510: which of the two typed-shape layout entry points a `new` site emits,
/// and where. Split out of `new.rs` to keep it under the 2000-line cap.
pub(crate) mod typed_shape_init;
mod ui_styling;
mod ui_tables;
pub(crate) mod web_ffi;
mod web_storage;
mod written_member;

use buffer_intrinsic::{try_emit_buffer_equals_intrinsic, try_emit_buffer_read_intrinsic};
use builtin::lower_builtin_new;
use jsx::try_rewrite_perry_tui_jsx_intrinsic;
// `options/` (#1099): the options-object-literal lowering family,
// split by native-API surface (notification / abort / fetch) under
// `options/`. Bring the per-surface entry points + shared helpers
// into this module's scope so the existing `super::<name>` call
// sites in sibling submodules (builtin/native/ui_styling) keep
// resolving unchanged after the split.
use options::{
    get_raw_string_ptr, lower_fetch_native_method, lower_notification_schedule, raw_string_ptr_of,
};
// `native_table.rs` (#1099): the ~5k-row `NATIVE_MODULE_TABLE` data +
// arg/ret kind types. The dispatch consumers below
// (`native_module_lookup`, `lower_native_module_dispatch`) live in
// `native_module_dispatch.rs` now and pull these in via `super::`.
use native_table::{NATIVE_MODULE_TABLE, NativeArgKind, NativeModSig, NativeRetKind};
use ui_styling::apply_inline_style;

// Re-export `ui_tables.rs` items under their pre-split `super::<name>`
// names so siblings (`native.rs`, `extern_func.rs`) keep resolving the
// table-lookup family and `lower_perry_ui_table_call` unchanged.
pub(super) use ui_tables::{
    lower_perry_ui_table_call, perry_audio_table_lookup, perry_background_table_lookup,
    perry_i18n_table_lookup, perry_ios_table_lookup, perry_media_table_lookup,
    perry_plugin_instance_method_lookup, perry_plugin_table_lookup, perry_system_table_lookup,
    perry_ui_instance_method_lookup, perry_ui_table_lookup, perry_updater_table_lookup,
};
// Same for `native_module_dispatch.rs` — `native.rs` consumes both
// `native_module_lookup` and `lower_native_module_dispatch` via
// `super::`.
pub(super) use native_module_dispatch::{lower_native_module_dispatch, native_module_lookup};
// And the closure-analysis helpers — `native.rs` uses them via
// `super::` for the perry/thread thread-safety check.
pub(super) use closure_analysis::{
    ThreadClosureHazard, collect_closure_introduced_ids, find_outer_writes_stmt,
    find_thread_hazard_in_body, hazardous_module_global_ids, is_thread_transferable_global_type,
};

// Re-export pub(crate) so callers outside this module (e.g.
// `crate::expr::use crate::lower_call::lower_native_method_call;`)
// keep resolving — `pub(super)` on the native fn would shadow them.
pub(crate) use native::lower_native_method_call;
// Re-export pub(crate) `new.rs` items consumed outside this module
// (codegen.rs / expr.rs / stmt.rs) so `crate::lower_call::lower_new`
// etc. keep resolving after the split.
pub(crate) use builtin::lower_global_intrinsic_new;
pub(crate) use field_init::{
    FieldInitMode, apply_field_initializers_recursive, root_fields_follow_super,
};
pub(crate) use new::{
    emit_class_capture_writeback, lower_new, lower_new_checked, lower_new_member_captured,
};
pub(crate) use new_ctor_args::{
    CaptureFill, bind_inline_constructor_params, box_inline_constructor_params,
    call_imported_parent_ctor, restore_inline_constructor_scope, store_inline_constructor_param,
};
// The derived-ctor no-super static-throw predicates (shared with the
// standalone-ctor-symbol path in `codegen/method.rs`, which is the default
// `new` lowering when `force_ctor_call` redirects construction to the shared
// symbol instead of inlining). Refs class/subclass/builtin-objects/*/
// super-must-be-called.
pub(crate) use new_helpers::{
    check_derived_completion, check_stored_this, ctor_body_calls_super,
    ctor_body_closure_calls_super, ctor_body_has_value_return, ctor_body_lexically_contains_arrow,
    ctor_body_uses_new_target, ctor_chain_can_replace_this, ctor_chain_has_value_return,
    default_ctor_dynamic_parent_owner,
};
// #6325 / #6326: the class-chain walk to a native base whose surface perry
// stamps onto the instance, plus its init emitter. Shared by the implicit
// (no-own-ctor) `new` path in `new.rs` and the explicit-`super()` arm in
// `expr/this_super_call.rs`, which are the two places a derived constructor can
// reach the base.
pub(crate) use new_helpers::{
    NativeInstanceBase, emit_native_instance_base_init, exotic_builtin_base_in_chain,
    native_instance_base_in_chain,
};
// `extract_options_fields` is consumed by `expr.rs` as
// `crate::lower_call::extract_options_fields` — keep that path stable.
pub(crate) use options::{
    branch_values, config_defined, config_or, config_reads_of, config_typeof_is,
    extract_literal_options, extract_options_fields, if_config_defined, with_config_reads,
};
// `iter_native_module_table` is consumed by `lib.rs`'s public manifest
// API as `lower_call::iter_native_module_table` — keep that path stable.
pub(crate) use native_table::iter_native_module_table;

/// #7154: lower a direct call's argument list with each already-evaluated
/// argument protected across the evaluation of the ones that follow it.
///
/// An argument list is evaluated left to right, and every value produced so
/// far lives in a bare SSA register while the later ones are lowered. The
/// cross-module `perry_fn_<src>__<name>` path lowered the whole list in a
/// plain `for a in args` loop with no protection at all, so
/// `f(URL, "GET", {…}, Schema.array(), body => …)` — the `sfw-registry`
/// reproducer's `defineApiCall(…)` shape — leaves arguments 1 and 2 naming
/// pre-collection addresses the moment an evacuating minor lands in argument
/// 3, 4 or 5. It does: argument 3 is an object literal (allocates), argument 4
/// runs user code with its own loop back-edge polls, argument 5 allocates a
/// closure.
///
/// The two string literals are the case that faulted, and they are the *cheap*
/// case to fix. A literal lowers to a load of a `__perry_init_strings_*` handle
/// global, which IS a registered root — so the string is never swept — but an
/// evacuating cycle REWRITES that global while the register keeps the pre-move
/// address. [`OperandProtection::Reload`] re-emits the load below the collection
/// point and costs no runtime call at all. Measured at the fault: the handle
/// global held the post-move address, the register held the retired from-space
/// one.
///
/// Each argument's window is "everything after it", so an argument list
/// nothing allocating follows emits exactly the IR it emitted before —
/// `operand_protection` routes it to `Reuse` and nothing is pushed.
///
/// Returns the values to pass and the scope for [`emit_rooted_call`].
///
/// The scope ESCAPES rather than being owned by a closure, and the reason is
/// `func_ref.rs` rather than this function: its four specialized-ABI dispatch
/// arms split the block, so the release must sit in a merge that post-dominates
/// all of them, ~450 lines below. [`crate::rooting::open_rooted_group`] states
/// what escaping does and does not leave writable.
///
/// [`OperandProtection::Reload`]: crate::rooting
pub(crate) fn lower_call_args_rooted<'a>(
    ctx: &mut FnCtx<'_>,
    args: &'a [Expr],
) -> Result<(Vec<String>, crate::rooting::RootedGroup<'a>)> {
    lower_call_args_rooted_across(ctx, args, false)
}

/// [`lower_call_args_rooted`] for a caller that may collect between the last
/// argument and the call (`marshal`: it packs arguments into arrays). Every
/// argument is then rooted, and the caller re-reads each one from the group.
pub(crate) fn lower_call_args_rooted_across<'a>(
    ctx: &mut FnCtx<'_>,
    args: &'a [Expr],
    marshal: bool,
) -> Result<(Vec<String>, crate::rooting::RootedGroup<'a>)> {
    let mut group = crate::rooting::open_rooted_group(args.len());
    for (i, arg) in args.iter().enumerate() {
        // The window is "can anything between this argument and the consuming
        // call collect?", which for a plain direct call is the arguments that
        // follow it.
        let collects =
            marshal || crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
        // R-HEAL-ARG: a holder of a moved Array passes the live head and
        // keeps it (`heal_holder::heal_argument`). The value is the same
        // Array, and an argument expression is never re-lowered (only a
        // string literal is reloadable).
        let value = crate::expr::lower_expr(ctx, arg)?;
        let value = crate::expr::heal_holder::heal_argument(ctx, arg, &value)?;
        group.adopt(ctx, arg, &value, collects);
    }
    let values = group.reread_all(ctx)?;
    Ok((values, group))
}

/// [`lower_call_args_rooted`] for operands that are not one contiguous
/// `&[Expr]` — the sub-expressions an `Expr::Foo { a, b }` variant names
/// (#11789 sweep). Operand `i` is rooted across exactly the operands after it,
/// all are re-read below the last, and the caller releases the returned group
/// BELOW the call that consumes them.
pub(crate) fn lower_operand_list_rooted<'a>(
    ctx: &mut FnCtx<'_>,
    operands: &[&'a Expr],
) -> Result<(Vec<String>, crate::rooting::RootedGroup<'a>)> {
    let mut group = crate::rooting::open_rooted_group(operands.len());
    for (i, operand) in operands.iter().enumerate() {
        let collects =
            crate::rooting::any_operand_may_collect(ctx, operands[i + 1..].iter().copied());
        group.lower(ctx, operand, collects)?;
    }
    let values = group.reread_all(ctx)?;
    Ok((values, group))
}

/// [`lower_call_args_rooted`] with one leading operand: a receiver, a callee or
/// a namespace object, which is evaluated BEFORE the arguments and is live
/// across every one of them (#11789 sweep).
///
/// It is the same group with the same windows — the leading operand is rooted
/// across all the arguments, argument `i` across the ones after it — and the
/// same contract: the caller releases the returned group BELOW the consuming
/// call. The leading operand is returned separately because every caller binds
/// it to its own name; the arguments stay in lowering order.
pub(crate) fn lower_operands_rooted<'a>(
    ctx: &mut FnCtx<'_>,
    first: &'a Expr,
    args: &'a [Expr],
) -> Result<(String, Vec<String>, crate::rooting::RootedGroup<'a>)> {
    lower_operands_rooted_checked(ctx, first, args, None)
}

/// Runs on the value of the leading operand before the first argument is evaluated.
pub(crate) type OperandCheck<'a> = Option<&'a mut dyn FnMut(&mut FnCtx<'_>, &str)>;

/// [`lower_operands_rooted`] with `check` run on the leading operand's value
/// after it is evaluated and before the first argument is: a receiver whose
/// member read throws (ToObject of `null`/`undefined`, ECMA-262 13.3.6.1
/// EvaluateCall step 3 before step 6's ArgumentListEvaluation) must throw
/// before any argument runs code.
pub(crate) fn lower_operands_rooted_checked<'a>(
    ctx: &mut FnCtx<'_>,
    first: &'a Expr,
    args: &'a [Expr],
    check: OperandCheck<'_>,
) -> Result<(String, Vec<String>, crate::rooting::RootedGroup<'a>)> {
    let mut group = crate::rooting::open_rooted_group(1 + args.len());
    let collects = crate::rooting::any_operand_may_collect(ctx, args.iter());
    let first_index = group.lower(ctx, first, collects)?;
    if let Some(check) = check {
        let value = group.reread(ctx, first_index)?;
        check(ctx, &value);
    }
    for (i, arg) in args.iter().enumerate() {
        let collects = crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
        group.lower(ctx, arg, collects)?;
    }
    let mut values = group.reread_all(ctx)?;
    let first_value = values.remove(0);
    Ok((first_value, values, group))
}

/// [`lower_operands_rooted`] for a leading operand the caller EMITTED rather
/// than lowered from an `Expr` — a namespace object materialised by a runtime
/// call, say. It is adopted into the group before the first argument is
/// lowered, exactly as a lowered receiver is.
pub(crate) fn lower_args_after_emitted_rooted<'a>(
    ctx: &mut FnCtx<'_>,
    first: &str,
    args: &'a [Expr],
) -> Result<(String, Vec<String>, crate::rooting::RootedGroup<'a>)> {
    let mut group = crate::rooting::open_rooted_group(1 + args.len());
    let collects = crate::rooting::any_operand_may_collect(ctx, args.iter());
    let first_root = group.adopt_emitted(ctx, crate::rooting::Repr::Boxed, first, collects);
    for (i, arg) in args.iter().enumerate() {
        let collects = crate::rooting::any_operand_may_collect(ctx, args[i + 1..].iter());
        group.lower(ctx, arg, collects)?;
    }
    let first_value = group.reread_emitted(ctx, first_root);
    let values = group.reread_all(ctx)?;
    Ok((first_value, values, group))
}

/// Emit a direct call over an already-lowered argument list, then release the
/// [`lower_call_args_rooted`] scope.
///
/// The release has to sit BELOW the call, not above it: the callee allocates
/// while reading these arguments, so the slots have to outlive the call itself.
pub(crate) fn emit_rooted_call(
    ctx: &mut FnCtx<'_>,
    fname: &str,
    lowered: &[String],
    group: crate::rooting::RootedGroup<'_>,
) -> String {
    let arg_slices: Vec<(crate::types::LlvmType, &str)> = lowered
        .iter()
        .map(|s| (crate::types::DOUBLE, s.as_str()))
        .collect();
    let result = ctx.block().call(crate::types::DOUBLE, fname, &arg_slices);
    group.release(ctx);
    result
}

/// Widest call the per-arity `js_closure_call{N}` runtime entry points take.
pub(crate) const MAX_FIXED_CLOSURE_CALL_ARGS: usize = 16;

/// Dispatch an unboxed closure handle over already-lowered arguments through
/// the closure-call ABI as a PLAIN call (receiver `undefined`).
pub(crate) fn emit_closure_handle_call(
    ctx: &mut FnCtx<'_>,
    closure_handle: &str,
    args: &[String],
) -> String {
    emit_closure_handle_call_this(
        ctx,
        closure_handle,
        crate::expr::body_call::JS_THIS_UNDEFINED,
        args,
    )
}

/// [`emit_closure_handle_call`] for a call site that names its callee:
/// `callee_text` is the operand `pending_callee_text_operand` returns. A
/// callee that is not callable throws `<callee> is not a function`; calls
/// wider than [`MAX_FIXED_CLOSURE_CALL_ARGS`] and sites without text take
/// the unnamed entries.
pub(crate) fn emit_closure_handle_call_named(
    ctx: &mut FnCtx<'_>,
    closure_handle: &str,
    args: &[String],
    callee_text: &str,
) -> String {
    use crate::types::{DOUBLE, I64, PTR};
    if callee_text == "null" {
        return emit_closure_handle_call(ctx, closure_handle, args);
    }
    if args.len() > MAX_FIXED_CLOSURE_CALL_ARGS {
        return emit_wide_closure_call(
            ctx,
            closure_handle,
            crate::expr::body_call::JS_THIS_UNDEFINED,
            args,
            Some(callee_text),
        );
    }
    let runtime_fn = format!(
        "{}_text",
        crate::runtime_abi::JS_CLOSURE_CALL_ENTRIES[args.len()]
    );
    let mut call_args: Vec<(crate::types::LlvmType, &str)> = Vec::with_capacity(args.len() + 3);
    call_args.push((I64, closure_handle));
    call_args.push((I64, crate::expr::body_call::JS_THIS_UNDEFINED));
    call_args.extend(args.iter().map(|value| (DOUBLE, value.as_str())));
    call_args.push((PTR, callee_text));
    ctx.block().call(DOUBLE, &runtime_fn, &call_args)
}

/// Dispatch an unboxed closure handle with receiver `this_bits` (the
/// receiver's NaN-boxed bits, `i64`, already re-read from its root by the
/// caller — nothing between here and the dispatch collects).
///
/// Up to [`MAX_FIXED_CLOSURE_CALL_ARGS`] arguments use the per-arity
/// `js_closure_call{N}(closure, this, ...)` register entry points. Wider
/// calls marshal the arguments into an entry-block `[N x double]` buffer and
/// dispatch through `js_closure_call_array(closure, this, args_ptr, argc)`,
/// which owns arbitrary-arity dispatch including rest bundling (#3527).
/// #10420: every closure-value call site used to either reject a 17th
/// argument at compile time or truncate the list to 16; they all route here.
///
/// The buffer is NOT a GC root, so callers pass values that are already valid
/// below their last collection point; nothing emitted between the stores and
/// the call can collect.
pub(crate) fn emit_closure_handle_call_this(
    ctx: &mut FnCtx<'_>,
    closure_handle: &str,
    this_bits: &str,
    args: &[String],
) -> String {
    use crate::types::{DOUBLE, I64};
    if args.len() <= MAX_FIXED_CLOSURE_CALL_ARGS {
        let runtime_fn = crate::runtime_abi::JS_CLOSURE_CALL_ENTRIES[args.len()];
        let mut call_args: Vec<(crate::types::LlvmType, &str)> = Vec::with_capacity(args.len() + 2);
        call_args.push((I64, closure_handle));
        call_args.push((I64, this_bits));
        call_args.extend(args.iter().map(|value| (DOUBLE, value.as_str())));
        return ctx.block().call(DOUBLE, runtime_fn, &call_args);
    }
    emit_wide_closure_call(ctx, closure_handle, this_bits, args, None)
}

/// The call of a function value the site has proven to be a live closure
/// cell (heap pointer, GC kind CLOSURE, not forwarded): what
/// `js_closure_call{N}` does for a plain body, at the site. A body is plain
/// for `argc` arguments when its info's `plain_params` word admits them
/// (`JsFunctionInfo::plain_params`, written once with `code`): the call then
/// is `info.code(closure, this, args...)` with nothing between. Every other
/// value (a bound function, a rest or `arguments` body, a native) takes the
/// entry, which routes it. The test is the entry's own first step, not a
/// guess: both edges are the same operation.
pub(crate) fn emit_closure_cell_call_this(
    ctx: &mut FnCtx<'_>,
    closure_handle: &str,
    this_bits: &str,
    args: &[String],
) -> String {
    if args.len() > MAX_FIXED_CLOSURE_CALL_ARGS || !proven_call::native_abi(ctx) {
        return emit_closure_handle_call_this(ctx, closure_handle, this_bits, args);
    }
    let entry_idx = ctx.new_cold_block("ccall.entry");
    let merge_idx = ctx.new_block("ccall.merge");
    let entry_l = ctx.block_label(entry_idx);
    let merge_l = ctx.block_label(merge_idx);
    let (plain, plain_end) =
        emit_plain_body_call(ctx, closure_handle, this_bits, args, &entry_l, &merge_l);
    ctx.current_block = entry_idx;
    let entry = emit_closure_handle_call_this(ctx, closure_handle, this_bits, args);
    let entry_end = ctx.block().label.clone();
    ctx.block().br(&merge_l);
    ctx.current_block = merge_idx;
    ctx.block().phi(
        crate::types::DOUBLE,
        &[
            (plain.as_str(), plain_end.as_str()),
            (entry.as_str(), entry_end.as_str()),
        ],
    )
}

/// The plain-body call of a live closure cell (see
/// [`emit_closure_cell_call_this`]): `info.plain_params` admits `args`, then
/// `info.code(closure, this, args...)`, whose result and end label are
/// returned; the call block branches to `merge_l`. A body that is not plain
/// for this count branches to `decline_l`, which must be the complete call.
fn emit_plain_body_call(
    ctx: &mut FnCtx<'_>,
    closure_handle: &str,
    this_bits: &str,
    args: &[String],
    decline_l: &str,
    merge_l: &str,
) -> (String, String) {
    use crate::types::{I8, I16, I64, PTR};
    let info_offset = crate::target_layout::closure_info_offset_bytes(ctx.target_triple);
    let plain_idx = ctx.new_block("ccall.plain");
    let plain_l = ctx.block_label(plain_idx);
    let entry_l = decline_l;
    let info = {
        let blk = ctx.block();
        let cell = blk.inttoptr(I64, closure_handle);
        let ip = blk.gep(I8, &cell, &[(I64, &info_offset.to_string())]);
        let info = blk.load(PTR, &ip);
        let pp = blk.gep(
            I8,
            &info,
            &[(
                I64,
                &crate::runtime_abi::JS_FUNCTION_INFO_PLAIN_PARAMS_OFFSET.to_string(),
            )],
        );
        // Stored `params + 1`, zero when no direct call is permitted: the
        // wrapping decrement makes that `u16::MAX`, above every argc.
        let stored = blk.load(I16, &pp);
        let params = blk.sub(I16, &stored, "1");
        let admits = blk.icmp_ule(I16, &params, &args.len().to_string());
        blk.cond_br(&admits, &plain_l, entry_l);
        info
    };
    ctx.current_block = plain_idx;
    let blk = ctx.block();
    let code = blk.load(PTR, &info);
    let r = crate::expr::body_call::emit_js_body_call(
        blk,
        crate::expr::body_call::JsBody::Pointer(&code),
        closure_handle,
        this_bits,
        args,
    );
    let end = blk.label.clone();
    blk.br(merge_l);
    (r, end)
}

/// The over-wide arm of [`emit_closure_handle_call_this`]: the arguments go
/// through an entry-block buffer to `js_closure_call_array`, or to its `_text`
/// twin when the site names its callee (`callee_text`, a pool operand).
fn emit_wide_closure_call(
    ctx: &mut FnCtx<'_>,
    closure_handle: &str,
    this_bits: &str,
    args: &[String],
    callee_text: Option<&str>,
) -> String {
    use crate::types::{DOUBLE, I64, PTR};
    let n = args.len();
    let buf = ctx.func.alloca_entry_array(DOUBLE, n);
    let blk = ctx.block();
    for (i, value) in args.iter().enumerate() {
        let slot = blk.gep(DOUBLE, &buf, &[(I64, &i.to_string())]);
        blk.store(DOUBLE, value, &slot);
    }
    let argc = n.to_string();
    let mut call_args = vec![
        (I64, closure_handle),
        (I64, this_bits),
        (PTR, buf.as_str()),
        (I64, argc.as_str()),
    ];
    match callee_text {
        Some(text) => {
            call_args.push((PTR, text));
            blk.call(DOUBLE, "js_closure_call_array_text", &call_args)
        }
        None => blk.call(DOUBLE, "js_closure_call_array", &call_args),
    }
}

/// One array a rest/`arguments` call has to materialize from its argument
/// list: every argument from `from` onwards, optionally flagged as an
/// `arguments` object.
///
/// A call needs one of these for a real `...rest` binding, one for a synthetic
/// `arguments` param — and #1816's shape needs BOTH, from different offsets
/// over the same already-lowered arguments.
pub(crate) struct RestBundle {
    /// First argument index to bundle. `0` for a synthetic `arguments`
    /// (which must reflect ALL passed args); `fixed_count` for a real rest.
    pub from: usize,
    /// Emit `js_array_mark_arguments_object` over the finished array.
    pub mark_arguments_object: bool,
}

/// The fixed-parameter count and bundles for a callee with a trailing `...rest`.
/// When the synthesized `arguments` slot follows that rest (`rest_and_arguments`),
/// it takes a second bundle over every argument, as `func_ref.rs` does.
pub(crate) fn rest_param_bundles(
    declared_count: usize,
    rest_and_arguments: bool,
) -> (usize, Vec<RestBundle>) {
    let fixed_count = declared_count.saturating_sub(if rest_and_arguments { 2 } else { 1 });
    let mut bundles = vec![RestBundle {
        from: fixed_count,
        mark_arguments_object: false,
    }];
    if rest_and_arguments {
        bundles.push(RestBundle {
            from: 0,
            mark_arguments_object: false,
        });
    }
    (fixed_count, bundles)
}

/// #7154: lower a rest/`arguments` call's argument list with every value
/// protected across the array construction that follows it.
///
/// This is [`lower_call_args_rooted`]'s twin for the rest path, and it is a
/// separate function because the hazard is strictly larger: the rest arm has **two**
/// registers to protect, not one (the non-rest arm is #7240):
///
///  1. **The fixed parameters**, exactly as in the non-rest arm — except their
///     window does not end when the last argument is lowered. The rest array
///     is materialized *afterwards*, and materializing it runs
///     `js_array_alloc` plus one `js_array_push_f64` per trailing argument,
///     every one of which allocates. So a combinator that re-reads once, at the
///     end of the operand list, is the wrong tool here: the collection points
///     it must re-read below are a step it never sees.
///
///  2. **The accumulator itself** — and this is the one with no analogue in
///     the non-rest arm. A RAW `*mut ArrayHeader` in a bare SSA register, threaded through
///     the push loop, would hold the ONLY reference to every argument pushed so far while
///     the NEXT argument's expression is lowered — arbitrary user code — and a minor in
///     that window would be free to sweep it.
///     [`crate::rooting::RootedGroup::begin_array`] is that shape, and it lives
///     in the same scope as the operands so one release covers both.
///
/// `collects` is unconditionally true for the fixed parameters, and that is a
/// statement about the code rather than a conservative shrug: the rest array
/// is materialized on every path (a callee's rest binding must be `[]` even
/// when nothing trailing was passed), so `js_array_alloc` is always between a
/// fixed parameter and the call that consumes it. Scalar arguments still cost
/// nothing — the protection decision routes anything
/// `expr_is_known_non_pointer_shadow_value` proves is not a heap reference to
/// `Reuse`.
///
/// Returns the values to pass — fixed parameters first, re-read from their
/// roots, then one boxed array per [`RestBundle`] — and the scope for
/// [`emit_rooted_call`].
///
/// The operands and the accumulator arrays are ONE temp-root scope, and the per-element
/// re-reads are a loop rather than a point (#7615 slice 5). Both live in the
/// [`crate::rooting::RootedGroup`], so one release drops the whole stack.
pub(crate) fn lower_rest_call_args_rooted<'a>(
    ctx: &mut FnCtx<'_>,
    args: &'a [Expr],
    fixed_count: usize,
    bundles: &[RestBundle],
) -> Result<(Vec<String>, crate::rooting::RootedGroup<'a>)> {
    use crate::types::I64;

    let mut group = crate::rooting::open_rooted_group(args.len());
    // Incrementally, one argument at a time: root each BEFORE the next is
    // lowered. Lowering the whole list and rooting it afterwards is not merely
    // late, it is worse than doing nothing — by then an earlier value may
    // already have been swept and the push publishes a dangling pointer into a
    // slot the collector scans.
    for arg in args {
        group.lower(ctx, arg, true)?;
    }

    let mut lowered: Vec<String> = Vec::with_capacity(fixed_count + bundles.len());

    // Build every array FIRST and leave each one in its slot, then read them
    // all back at the end. Building array 2 allocates, so array 1's pointer
    // must not be sitting in a bare register while it happens — #1816's shape
    // wants both a `...rest` and an `arguments` bundle over the same list, and
    // that second `js_array_alloc` is a collection point for the first array
    // exactly as the push loop is for its elements.
    let mut accs: Vec<crate::rooting::AccArray> = Vec::with_capacity(bundles.len());
    for bundle in bundles {
        let count = args.len().saturating_sub(bundle.from);
        // Build it the way an array literal of the same width is built: ONE
        // inline bump allocation and N stores. `js_array_alloc` + one
        // `js_array_push_f64` per element re-classified the receiver,
        // re-noted the slot layout and re-checked the barrier on every push —
        // 1,586 instructions for `f(a, b, c)` into a three-element rest.
        // Every element is re-read from the group's slots AFTER the
        // allocator's collecting slow arm, and the finished
        // array is adopted into the same scope, so the next bundle's
        // allocation cannot sweep it.
        if count > 0 && count <= crate::expr::INLINE_ARRAY_MAX_ELEMENTS {
            let rest_args = &args[bundle.from..];
            let canonical_raw_f64: Vec<bool> = rest_args
                .iter()
                .map(|e| crate::type_analysis::expr_produces_canonical_raw_f64(ctx, e))
                .collect();
            let layout_notes_needed: Vec<bool> = rest_args
                .iter()
                .map(|e| !crate::expr::expr_produces_non_pointer_bits_by_construction(ctx, e))
                .collect();
            let all_numeric = rest_args
                .iter()
                .all(|e| crate::type_analysis::is_numeric_expr(ctx, e));
            let arr = crate::expr::emit_array_from_lowered_values(
                ctx,
                count,
                &canonical_raw_f64,
                &layout_notes_needed,
                all_numeric,
                |ctx| {
                    (bundle.from..group.len())
                        .map(|i| group.reread(ctx, i))
                        .collect()
                },
            )?;
            accs.push(group.adopt_array(ctx, &arr));
            continue;
        }
        let cap = (count as u32).to_string();
        let acc = group.begin_array(ctx, &cap);
        for i in bundle.from..group.len() {
            // Re-read per element: the previous push allocated, so the register
            // this argument was lowered into is already stale.
            let value = group.reread(ctx, i)?;
            group.push_array(ctx, acc, &value);
        }
        accs.push(acc);
    }

    // Below every allocation now. `js_array_mark_arguments_object` only sets a
    // flag bit and hands the same pointer back (`array/header.rs:1046`), so it
    // is safe between the slot read and the box.
    let mut boxed_bundles: Vec<String> = Vec::with_capacity(bundles.len());
    for (bundle, acc) in bundles.iter().zip(accs.iter()) {
        let mut current = group.read_array(ctx, *acc);
        if bundle.mark_arguments_object {
            current = ctx
                .block()
                .call(I64, "js_array_mark_arguments_object", &[(I64, &current)]);
        }
        boxed_bundles.push(crate::expr::nanbox_pointer_inline(ctx.block(), &current));
    }

    let undefined_lit = crate::nanbox::double_literal(f64::from_bits(crate::nanbox::TAG_UNDEFINED));
    for i in 0..fixed_count {
        lowered.push(if i < group.len() {
            group.reread(ctx, i)?
        } else {
            undefined_lit.clone()
        });
    }
    lowered.extend(boxed_bundles);

    Ok((lowered, group))
}

/// Lower a `Call` expression. Two shapes are supported:
/// 1. `FuncRef(id)(args...)` — direct call to a user function by HIR id.
/// 2. `console.log(expr)` where `expr` lowers to a double — emits a
///    `js_console_log_number` call and returns `0.0` as the statement value.
pub(crate) fn lower_call(ctx: &mut FnCtx<'_>, callee: &Expr, args: &[Expr]) -> Result<String> {
    // R-LIT-ACCESSOR: the source-ordered builder of a static-key literal
    // with accessors is the literal, born with its final keys.
    if let Some(value) = crate::expr::accessor_literal::try_lower(ctx, callee, args)? {
        return Ok(value);
    }
    if let Some(value) = using_call::try_lower(ctx, callee, args)? {
        return Ok(value);
    }
    // `performance.now()` in a program that reads `performance` no other way
    // and links no perf_hooks family is the clock
    // (`CompileOptions::performance_now_is_clock`).
    if perry_hir::folded_call::global_performance_now(callee, args)
        && ctx.performance_now_is_clock.get()
    {
        return Ok(ctx
            .block()
            .call(crate::types::DOUBLE, "js_performance_now", &[]));
    }
    // R-PERF-NOW-UNBORN / R-STDOUT-WRITE-UNBORN: a builtin called on a lazily
    // born receiver without its birth, when the runtime proves the read.
    if let Some(value) = unborn_site::try_lower(ctx, callee, args)? {
        return Ok(value);
    }
    lower_call_ordinary(ctx, callee, args)
}

/// [`lower_call`] past the sites that answer before the ordinary call (a
/// declined `unborn_site` takes it).
fn lower_call_ordinary(ctx: &mut FnCtx<'_>, callee: &Expr, args: &[Expr]) -> Result<String> {
    if let Expr::PropertyGet {
        object,
        property,
        byte_offset,
        ..
    } = callee
        && !ctx.wpfacts_off
        && matches!(object.as_ref(), Expr::LocalGet(_))
        && ctx
            .wpfacts
            .method_calls
            .get(&(*byte_offset, property.clone()))
            .is_some_and(|record| record.5)
    {
        let value = property_get::try_lower_proven_method_call(ctx, callee, args)?;
        debug_assert!(
            value.is_some(),
            "imported receiver must have a materialized public entry"
        );
        if let Some(value) = value {
            return Ok(value);
        }
    }
    if let Some(value) = property_get::try_lower_certified_map(ctx, callee, args)? {
        return Ok(value);
    }
    if let Some(value) = crate::lower_string_method::try_lower_certified_string(ctx, callee, args)?
    {
        return Ok(value);
    }
    if let Some(value) =
        crate::lower_string_method::try_lower_loop_string_receiver(ctx, callee, args)?
    {
        return Ok(value);
    }
    if let Some(value) = member_call::try_lower(ctx, callee, args)? {
        return Ok(value);
    }
    // b1: a call the facts prove a field element read is that read.
    if let Some(value) = field_read_call::try_lower(ctx, callee, args)? {
        return Ok(value);
    }
    // VR-3b: a typed call of a record `$sig` (`record_sig`).
    if let Some(value) = crate::codegen::record_sig::try_lower_value_call(ctx, callee, args)? {
        return Ok(value);
    }
    // P2: a typed method call enters `M$sig`.
    if let Some(value) =
        crate::codegen::signature_entry::try_lower_typed_method_call(ctx, callee, args)?
    {
        return Ok(value);
    }
    if let Some(value) = crate::expr::method_site::try_lower_proven_blob_method(ctx, callee, args)?
    {
        return Ok(value);
    }
    // HASOWN6: a call the facts prove is `hasOwnProperty.call(a0, a1)`.
    if let Some(value) = crate::expr::method_site::try_lower_proven_has_own_call(ctx, callee, args)?
    {
        return Ok(value);
    }
    // OHOP: a call the facts prove is `Object.prototype.hasOwnProperty` on
    // its receiver.
    if let Some(value) =
        crate::expr::method_site::try_lower_proven_has_own_method(ctx, callee, args)?
    {
        return Ok(value);
    }
    // ONCHANGE2: a call the facts prove runs one class method body calls it.
    if let Some(value) = property_get::try_lower_proven_method_call(ctx, callee, args)? {
        return Ok(value);
    }
    // R-PROTO-CALL: one that runs one function expression stored on a
    // prototype calls that body.
    if let Some(value) =
        index_split::with_call_site(callee, || proto_call::try_lower(ctx, callee, args))?
    {
        crate::codegen::facts_rep::witness_number_call(ctx, callee, &value);
        return Ok(value);
    }
    // The call's site offset, for every route that consults the call-site
    // argument intervals (`index_split::with_call_site`).
    let value = index_split::with_call_site(callee, || lower_call_routes(ctx, callee, args))?;
    // Check mode: a call the facts prove a Number returns a canonical double.
    crate::codegen::facts_rep::witness_number_call(ctx, callee, &value);
    Ok(value)
}

fn lower_call_routes(ctx: &mut FnCtx<'_>, callee: &Expr, args: &[Expr]) -> Result<String> {
    let _callee_cause = crate::fallback_diag::callee_cause(ctx, callee);
    // A static field used as a callee remains a property Reference:
    // P.f() binds P. Read-only StaticFieldGet lowering otherwise loses it.
    if let Expr::StaticFieldGet {
        class_name,
        field_name,
    } = callee
    {
        let reference = Expr::PropertyGet {
            byte_end: 0,
            object: Box::new(Expr::ClassRef(class_name.clone())),
            property: field_name.clone(),
            byte_offset: ctx.strings.pending_call_offset(),
        };
        return lower_call(ctx, &reference, args);
    }
    // #11826: a module-level TDZ check is an inline compare, never a call.
    if let Some(v) = crate::expr::tdz_module_check::try_lower(ctx, callee, args)? {
        return Ok(v);
    }
    // #5253: localize the `ReferenceError: X is not defined` thrown by the
    // unresolved-identifier runtime helper. A bare unresolved identifier
    // (`module`, winston's stray globals, …) lowers to
    // `Call { callee: ExternFuncRef("js_global_get_or_throw_unresolved"),
    // args: [name], byte_offset }` (perry-hir lower_expr). That helper throws a
    // ReferenceError through `js_referenceerror_new` → `make_stack`, which reads
    // `CURRENT_CALL_LOCATION`. Emit a `js_set_call_location` from the call's
    // recorded byte offset (set on `pending_call_offset` by the `Expr::Call`
    // dispatcher) before lowering the call, so the throw carries `at file:line`.
    // No-op in the default build; offset 0 (synthesized refs) resolves to none.
    if let Expr::ExternFuncRef { name, .. } = callee {
        // Named builtin imports preload an ESM export cell before user code.
        // Unlike NativeModuleRef property reads, that synthesized call never
        // constructed a namespace or installed its prototype/static handlers.
        // Install only the named module before caching an undecorated callable
        // (e.g. AsyncResource without its own bind). Preserve module stripping.
        if name == "js_native_module_named_esm_export_value"
            && !ctx.import_function_prefixes.contains_key(name)
        {
            if let [Expr::String(module), Expr::String(property)] = args
                && let Some(export) =
                    crate::native_export_value::prepare(ctx.strings, module, property, false)
            {
                return Ok(export.emit(ctx.block()));
            }
            if let Some(Expr::String(module)) = args.first() {
                if let Some(install) = crate::nm_install::nm_install_symbol(module) {
                    ctx.block().call_void(install, &[]);
                }
                // The parent bucket does not install object-valued submodules.
                // Populate the named cell only after its concrete value exists;
                // otherwise fs.promises snapshots an unresolved stub.
                if module.strip_prefix("node:").unwrap_or(module) == "fs"
                    && matches!(args.get(1), Some(Expr::String(property)) if property == "promises")
                    && let Some(install) =
                        crate::nm_install::nm_submod_install_symbol("fs_promises")
                {
                    ctx.block().call_void(install, &[]);
                }
            }
        }
        if name == "js_global_get_optional"
            && let [Expr::String(key)] = args
        {
            return crate::expr::property_get::globalget::lower_optional_global_read(ctx, key);
        }
        if name == "js_global_get_or_throw_unresolved" {
            let off = ctx.strings.pending_call_offset();
            crate::expr::calls::emit_call_location_at(ctx, off);
            if let [Expr::String(key)] = args {
                return crate::expr::property_get::globalget::lower_global_builtin_read(ctx, key);
            }
        }
    }

    // #5196: `proxy.method(args)` (e.g. `proxyArray.map(fn)`) — the fused
    // member-call form. Route through `js_native_call_method` so `this` binds
    // to the proxy and array methods iterate it through its `get` trap.
    if let Some(v) = crate::expr::proxy_reflect::try_lower_proxy_method_call(ctx, callee, args)? {
        return Ok(v);
    }

    // Early-firing branches (#1113 chained native method call, computed
    // `obj[str](...)`, CurrentStepClosure, closure-typed local).
    if let Some(v) = early_branches::try_lower_native_chain_method_call(ctx, callee, args)? {
        return Ok(v);
    }
    if let Some(v) = early_branches::try_lower_index_get_call(ctx, callee, args)? {
        return Ok(v);
    }
    if let Some(v) = early_branches::try_lower_current_step_closure_call(ctx, callee, args)? {
        return Ok(v);
    }
    // FVA: a call whose callee set the facts prove is a call of its bodies.
    if let Some(v) = proven_call::try_lower_proven_value_call(ctx, callee, args)? {
        return Ok(v);
    }
    if let Some(v) = proven_call::try_lower_proven_field_call(ctx, callee, args)? {
        return Ok(v);
    }
    if let Some(v) = proven_call::try_lower_proven_static_call(ctx, callee, args)? {
        return Ok(v);
    }
    if let Some(v) = early_branches::try_lower_closure_typed_local_call(ctx, callee, args)? {
        return Ok(v);
    }

    // Namespace member call (#636) — `ns.foo(...)` where `ns` is an
    // ExternFuncRef namespace import.
    if let Some(v) = namespace_call::try_lower_namespace_member_call(ctx, callee, args)? {
        return Ok(v);
    }

    // `Atomics.load(...)` / `Atomics.add(...)` and related namespace statics.
    if let Some(v) = atomics::try_lower_atomics_static_call(ctx, callee, args)? {
        return Ok(v);
    }

    // User function call via FuncRef.
    if let Some(v) = func_ref::try_lower_func_ref_call(ctx, callee, args)? {
        return Ok(v);
    }

    // Cross-module function call via ExternFuncRef.
    if let Some(v) = extern_func::try_lower_extern_func_call(ctx, callee, args)? {
        if crate::verify_facts::enabled() {
            crate::verify_facts::native_return(ctx, callee, &v);
        }
        return Ok(v);
    }

    // Scalar-replaced exact receiver method summaries, e.g.
    // `let p = new Point(x, y); p.sum()` where `sum` is proven to only read
    // numeric `this` fields. Must run before generic property-get method
    // dispatch, which requires a heap receiver.
    if let Some(v) = scalar_method::try_lower_scalar_replaced_method_call(ctx, callee, args)? {
        return Ok(v);
    }

    // #10501: `recv.#m(args)` — guard, then a direct vtable call.
    if let Some(v) = private_method::try_lower_private_method_call(ctx, callee, args)? {
        return Ok(v);
    }

    // `recv.#f(args)` of a private field or accessor: its value is called,
    // never a method found by name.
    if crate::expr::private_field_site::private_callee(ctx, callee).is_some()
        && let Some(v) = console_promise::try_lower_closure_call_fallthrough(ctx, callee, args)?
    {
        return Ok(v);
    }

    // A member of a node module or of a builtin that the program writes.
    if let Some(v) = written_member::try_lower_written_member_call(ctx, callee, args)? {
        return Ok(v);
    }

    // String / array / class / Map / Set / Promise / fetch / static /
    // instance method dispatch — the big PropertyGet branch.
    if let Some(v) = crate::codegen::signature_entry::with_method_site(callee, || {
        property_get::try_lower_property_get_method_call(ctx, callee, args)
    })? {
        return Ok(v);
    }

    // console.log / console.warn / console.error / …
    if let Some(v) = console_promise::try_lower_console_call(ctx, callee, args)? {
        return Ok(v);
    }

    // Promise.resolve / .reject / .all / .race / .allSettled +
    // Array.fromAsync.
    if let Some(v) = console_promise::try_lower_promise_static_call(ctx, callee, args)? {
        return Ok(v);
    }

    // `recv.method(args)` via `js_native_call_method` — catches
    // Map/Set/RegExp/Buffer methods on plain object fields.
    if let Some(v) = console_promise::try_lower_native_method_str_dispatch(ctx, callee, args)? {
        return Ok(v);
    }

    // Final fallthrough: closure-call via `js_closure_call<N>`.
    if let Some(v) = console_promise::try_lower_closure_call_fallthrough(ctx, callee, args)? {
        return Ok(v);
    }

    bail!(
        "perry-codegen: Call callee shape not supported ({}) with {} args",
        variant_name(callee),
        args.len()
    )
}

#[cfg(test)]
#[path = "performance_now_tests.rs"]
mod performance_now_tests;
