//! Expression codegen — Phase 2.
//!
//! Scope: numeric expressions (literals, LocalGet, Binary add/sub/mul/div,
//! Compare, direct FuncRef calls) plus the `console.log(<expr>)` sink. All
//! values are raw LLVM `double` — no NaN-boxing, no strings, no objects.
//!
//! Anything outside the supported shape returns an explicit "unsupported"
//! error so a user running `--backend llvm` on richer TypeScript gets a
//! one-line explanation instead of a silent broken binary.

use anyhow::Result;
use perry_hir::types::Type as HirType;
use perry_hir::{BinaryOp, CompareOp, Expr, UnaryOp};

use crate::block::LlBlock;

/// A tagged-template call site's word: a zero-initialized pointer-sized global
/// of the image's writable data (thread-local when the program starts
/// workers, so each agent keeps its own template object). The runtime fills
/// it with the site's template object and registers it as a global root
/// (`js_tagged_template_get_or_init`); an image restore resets it. Returns
/// the word's address operand.
pub(crate) fn emit_template_site_word(ctx: &mut FnCtx<'_>) -> String {
    let site = ctx.ic_site_counter;
    ctx.ic_site_counter += 1;
    let slot = format!("@{}_template", inline_cache_global_name(ctx, site));
    let tls = if ctx.program_has_worker {
        "thread_local "
    } else {
        ""
    };
    ctx.typed_parse_rodata
        .push(format!("{slot} = private {tls}global i64 0, align 8"));
    slot
}

/// [`emit_class_value`] behind a per-site cache: a zero-initialised global
/// (thread-local when the program starts workers, so each agent caches its
/// own class object) holds the NaN-boxed value after the first use. The object
/// is pinned for the agent's life, so the cached bits never go stale and the
/// slot needs no root.
pub(crate) fn emit_class_value_cached(ctx: &mut FnCtx<'_>, class_id: u32) -> String {
    let site = ctx.ic_site_counter;
    ctx.ic_site_counter += 1;
    let slot = format!("@{}_classval", inline_cache_global_name(ctx, site));
    let tls = if ctx.program_has_worker {
        "thread_local "
    } else {
        ""
    };
    ctx.typed_parse_rodata
        .push(format!("{slot} = private {tls}global double 0.0, align 8"));
    let cached = ctx.block().load(DOUBLE, &slot);
    let bits = ctx.block().bitcast_double_to_i64(&cached);
    let empty = ctx.block().icmp_eq(I64, &bits, "0");
    let from_l = ctx.block_label(ctx.current_block);
    let miss_idx = ctx.new_cold_block("classval.miss");
    let join_idx = ctx.new_block("classval.join");
    let miss_l = ctx.block_label(miss_idx);
    let join_l = ctx.block_label(join_idx);
    ctx.block().cond_br(&empty, &miss_l, &join_l);
    ctx.current_block = miss_idx;
    let fresh = emit_class_value(ctx.block(), class_id);
    ctx.block().store(DOUBLE, &fresh, &slot);
    ctx.block().br(&join_l);
    ctx.current_block = join_idx;
    ctx.block()
        .phi(DOUBLE, &[(&cached, &from_l), (&fresh, &miss_l)])
}
use crate::codegen::AppMetadata;
use crate::collectors::NativeRegionFactGraph;
use crate::function::LlFunction;
use crate::nanbox::double_literal;
use crate::native_value::{
    AliasState, BoundedBufferIndex, BoundsProof, BoundsState, BufferAccessMode, ExpectedNativeRep,
    GuardedBufferIndex, LoweredValue, MaterializationReason, NativeFactUse, NativeRep,
    NativeRepRecord,
};
use crate::strings::StringPool;
use crate::type_analysis::{is_bigint_expr, is_bool_expr, is_numeric_expr};
use crate::types::{DOUBLE, F32, I1, I8, I16, I32, I64, PTR};

// Issue #1098: expr.rs split into expr/ submodules. These are pure
// mechanical moves of self-contained helper clusters out of this file;
// `lower_expr` and the foundational types (`FnCtx`, `FlatConstInfo`)
// remain here. `pub(crate) use` keeps the public surface stable so
// existing `crate::expr::X` paths resolve unchanged.
pub(crate) mod agent_ptr;
pub(crate) mod borrowed_call;
pub(crate) mod function_bind;
pub(crate) mod layout_read;
pub(crate) mod record_witness;

/// `PERRY_SITE_STATS=1`: one stderr line `PERRY_SITE <kind>` per lowered
/// named-read site, for the step-5 site census (case 1 / case 2 / probe).
pub(crate) fn note_site(kind: &str) {
    use std::sync::OnceLock;
    static ON: OnceLock<bool> = OnceLock::new();
    if *ON.get_or_init(|| std::env::var("PERRY_SITE_STATS").as_deref() == Ok("1")) {
        eprintln!("PERRY_SITE {kind}");
    }
}
pub(crate) mod array_length;
mod array_literal;
pub(crate) mod array_proto_guard;
mod bitset_test;
pub(crate) mod body_call;
pub(crate) mod facts_string;
pub(crate) mod family_slot;
pub(crate) mod fill_birth;
#[cfg(test)]
mod fill_birth_tests;
pub(crate) mod folded_builtin_override;
pub(crate) mod hot_tls;
pub(crate) mod inline_birth;
pub(crate) mod literal_chunks;
mod literal_descriptor;
pub(crate) mod rest_elems;
pub(crate) mod rest_fields;
pub(crate) mod snap_argv_site;
pub(crate) mod snap_compare_site;
pub(crate) mod snap_env_site;
#[cfg(test)]
mod taidx1_tests;
/// A worker program's literal-descriptor IR, for the dialect reader's round trip.
#[cfg(test)]
pub(crate) fn literal_descriptor_worker_ir() -> String {
    literal_descriptor::tests::worker_program_ir()
}
#[cfg(test)]
mod member_update_class_field_tests;
#[cfg(test)]
mod rest_fields_tests;
pub(crate) mod stack_guard;
#[cfg(test)]
mod stack_guard_leaf_tests;
#[cfg(test)]
mod store_order_tests;
pub(crate) mod tdz_module_check;
pub(crate) use bitset_test::is_u32_bitset_test;
pub(crate) mod accessor_literal;
mod buffer_access;
mod buffer_views;
mod channel;
#[cfg(test)]
mod class_method_arguments_object_tests;
pub(crate) mod collection_brand;
pub(crate) mod collection_receiver;
pub(crate) mod facts_canonical;
pub(crate) mod facts_number;
mod helpers;
mod i32_fast_path;
mod index;
pub(crate) mod loop_carried;
#[cfg(test)]
mod loop_carried_tests;
pub(crate) mod nanbox_inline;
mod native_memory;
mod native_record;
pub(crate) mod numeric_order;
mod object_literal;
mod object_spread;
mod pod_layout_constants;
mod pod_record;
mod property_get_names;
mod proven_view_access;
mod proven_view_guarded;
mod range_facts;
mod regex_literal;
mod strings;
pub(crate) mod typed_feedback;
mod url_helpers;
mod v8_interop;
pub(crate) mod wpfacts_access;
mod write_barrier;

pub(crate) use crate::native_value::{materialize_js_value, materialize_js_value_without_record};
pub(crate) use array_literal::{
    INLINE_ARRAY_MAX_ELEMENTS, emit_array_from_lowered_values, lower_array_literal,
};
pub(crate) use buffer_access::{
    BufferAccessSpec, OutOfBoundsArm, access_facts_for_spec, byte_store_tonumber_on,
    byte_store_value_needs_tonumber, can_lower_buffer_access_without_calls,
    can_lower_integer_typed_array_store_value, emit_buffer_access_pointer,
    lower_buffer_access_proof, lower_buffer_load, lower_buffer_store, lower_typed_array_load,
    lower_typed_array_store,
};
pub(crate) use buffer_views::{
    alias_buffer_view_slot, attach_buffer_view_facts, attach_buffer_view_pointer_state_for_expr,
    buffer_access_materialization_reason, buffer_view_lowered_value, downgrade_buffer_alias,
    downgrade_buffer_aliases_in_expr, end_buffer_view_at_assignment,
    invalidate_buffer_view_pointer, invalidate_native_owned_views_for_dispose,
    native_arena_canonical_owner_id, record_native_arena_owner_assignment,
};
pub(crate) use channel::{
    extract_array_of_object_shape, lower_channel_reduction, try_match_channel_reduction,
    variant_name,
};
pub(crate) use collection_receiver::{select_collection_receiver, unbox_collection_receiver};
pub(crate) use helpers::{
    array_store_needs_layout_note, array_store_needs_write_barrier, buffer_alias_metadata_suffix,
    emit_all_pointer_array_declaration, emit_class_value, emit_string_addref_if_heap_string,
    expr_has_numeric_pointer_free_array_layout, expr_produces_fresh_heap_allocation,
    expr_produces_non_pointer_bits_by_construction, is_global_this_builtin_name, lend_str_handle,
    lower_expr_with_expected_type, lower_js_args_array, unbox_ffi_str_arg, unbox_pointer_or_null,
    unbox_str_handle, unbox_to_i64,
};
pub(crate) use i32_fast_path::{
    bind_flat_const_row, can_lower_expr_as_i32, can_lower_expr_as_i32_in_current_region,
    flat_const_index_get_target, imul_operand_i32_lowerable_in_current_region,
    is_exact_int32_write, is_known_i32_range, lower_expr_as_i32, lower_expr_native,
    lower_imul_operand_i32, lower_packed_u32_loop_index_get, selection_lowers_as_i32,
    try_flat_const_2d_int, try_lower_flat_const_index_get,
};
pub(crate) use i32_fast_path::{clamp_calls, exact as exact_sum, temps as i32_temps};
pub(crate) use index::lower_index_set_fast;
pub(crate) use logical_collections::{
    emit_private_site_cache, emit_private_site_guard, emit_private_template_inert,
};
pub(crate) use nanbox_inline::{
    i32_bool_to_nanbox, i32_to_nanbox, nanbox_bigint_inline, nanbox_pointer_inline,
    nanbox_pointer_inline_pub, nanbox_string_inline, nanbox_string_result,
};
pub(crate) use native_record::{array_kind_fact, effect_fact, raw_f64_layout_fact};
pub(crate) use object_literal::lower_object_literal;
pub(crate) use pod_record::{
    copy_pod_local, lower_and_store_initial_pod_field, lower_pod_local_reassignment,
    materialize_pod_local, materialize_pod_value_copy, new_materialized_slot,
    sync_assigned_pod_global, try_lower_pod_field_get, try_lower_pod_field_set,
};
pub(crate) use proven_view_access::{
    index_is_exact_i32_shape, is_proven_u32_view_read, local_is_proven_int_store_view,
    proven_view_receiver, try_lower_proven_view_checked_f64_load,
    try_lower_proven_view_checked_store, try_lower_proven_view_checked_u32_load,
};
pub(crate) use proven_view_guarded::{
    try_lower_proven_view_guarded_load, try_lower_proven_view_guarded_store,
};
pub(crate) use range_facts::{
    IntRange, IntRangeFact, bounds_for_buffer_access_width, effective_alias_state_for_access,
    forget_var_proofs, guarded_buffer_indices_for_condition, int_range_expr,
    invalidate_local_write_facts, local_value_alias_root, record_int_facts_for_let,
    record_int_facts_for_local_set, record_int_facts_for_update,
    record_local_value_alias_for_write, start_nonnegative, starts_nonnegative,
    while_condition_range_fact,
};
pub(crate) use range_facts::{facts_local_range, facts_local_ranges};
pub(crate) use strings::emit_string_literal_global;
pub(crate) use typed_feedback::{
    TypedFeedbackContract, TypedFeedbackKind, emit_typed_feedback_record_call,
    emit_typed_feedback_register_site, native_region_slug, typed_feedback_emission_enabled,
};
pub(crate) use url_helpers::lower_url_string_getter;
pub(crate) use v8_interop::{
    emit_v8_export_call, emit_v8_member_method_call, import_origin_suffix, import_origin_suffix_ns,
    try_static_class_name,
};
pub(crate) use write_barrier::{
    EVENT_EMITTER_INIT_KEYS, SlotStore, StoredValue, emit_array_numeric_write_note_on_block,
    emit_gated_root_nanbox_store, emit_jsvalue_slot_store_on_block,
    emit_jsvalue_slot_store_pointer_tested, emit_jsvalue_slot_store_pointer_tested_known,
    emit_jsvalue_slot_store_value_tested, emit_layout_note_slot_on_block,
    emit_may_carry_heap_pointer_check, emit_root_nanbox_store_for_expr,
    emit_root_nanbox_store_on_block, emit_scalar_aware_store_gated_on_pointerness,
    emit_write_barrier_birth_slots_generation_tested, emit_write_barrier_slot_generation_tested,
    emit_write_barrier_slot_on_block, emit_write_barrier_slot_value_and_generation_tested,
    lower_array_super_init, lower_event_emitter_async_resource_subclass_init,
    lower_event_emitter_subclass_init, lower_node_stream_super_init, lower_stream_super_init,
};

// Issue #1098 phase 3: the `FnCtx` definition stays in this trunk, but its
// bulky `record_lowered_value*` method family, the shadow-slot free helpers,
// and the `lower_expr` dispatch table moved into siblings to keep this file
// under 2000 lines. Inherent methods (`record_value`) need no re-export.
#[cfg(test)]
mod absent_element_tests;
#[cfg(test)]
mod array_callback_shape_tests;
#[cfg(test)]
mod array_push_guard_tests;
#[cfg(test)]
mod array_push_home_tests;
#[cfg(test)]
mod array_push_own_tests;
#[cfg(test)]
mod array_push_receiver_tests;
#[cfg(test)]
mod array_unshift_receiver_tests;
#[cfg(test)]
mod async_result_tests;
#[cfg(test)]
mod barrier1_tests;
#[cfg(test)]
mod barrier_stem_census_tests;
#[cfg(test)]
mod bounded_array_hole_tests;
#[cfg(test)]
mod class_evaluation_owner_tests;
#[cfg(test)]
pub(crate) mod class_field_barrier_tests;
#[cfg(test)]
mod class_field_get_shape_tests;
mod dispatch;
#[cfg(test)]
mod ek_prefix_tests;
#[cfg(test)]
mod entry_block_alloca_tests;
#[cfg(test)]
mod family_guard_tests;
#[cfg(test)]
mod field_hole_tests;
#[cfg(test)]
mod hit_path_access_tests;
#[cfg(test)]
mod index_append_layout_note_tests;
#[cfg(test)]
mod index_set_add_tests;
#[cfg(test)]
mod index_set_barrier_tests;
#[cfg(test)]
mod index_set_boxed_tests;
#[cfg(test)]
mod index_set_head_tests;
#[cfg(test)]
mod instanceof_imported_rhs_tests;
#[cfg(test)]
mod method_value_shape_tests;
#[cfg(test)]
mod oob_nan_tests;
#[cfg(test)]
mod private_callee_order_tests;
#[cfg(test)]
mod private_field_site_tests;
#[cfg(test)]
mod proven_view_guarded_tests;
mod record_value;
#[cfg(test)]
#[cfg(test)]
mod region_loop_tests;
mod repsel_gates;
mod scalar_slot_root;
pub(crate) mod shadow_inline;
#[cfg(test)]
mod typed_element_tests;
#[cfg(all(test, feature = "target-wasi"))]
mod wasm32_site_tests;
// `pub(crate)` because `rooting/temp_root.rs` binds a pooled
// temp alloca through the same shadow-slot emission every named local uses,
// and it lives outside `crate::expr`.
#[cfg(test)]
mod bounded_array_index_tests;
#[cfg(test)]
mod call_return_array_index_tests;
#[cfg(test)]
mod call_spread_rooting_tests;
#[cfg(test)]
mod issue7628_rooting_tests;
#[cfg(test)]
mod readonly_collection_tests;
#[cfg(test)]
mod regex_literal_tests;
pub(crate) mod shadow_slot;
#[cfg(test)]
mod slice7_rooting_tests;
#[cfg(test)]
mod slice8_rooting_tests;
mod slot_rep;
pub(crate) mod step_cells;
#[cfg(test)]
mod tagged_template_site_tests;
// #7128: the env-knob table and the pure `gates -> context flags` derivation.
// Every `FnCtx` construction site goes through `RepselContextFlags` so that a
// knob cannot silently acquire a second representation's sites again.
pub(crate) use repsel_gates::{RepselContextFlags, static_string_lowering_enabled};
// `body_context_denial` / `report_context_denial` / `MODULE_INIT_CONTEXT` are
// deliberately NOT re-exported (#7128): the only legitimate consumer is
// `repsel_gates::RepselContextFlags::derive`, and a `FnCtx` construction site
// that reaches for the structural rule directly lets the two gates drift back into one bool.
pub(crate) use slot_rep::{
    CanonicalI32Denial, PTR_SHAPE_NO_ACCESS_SITE, PTR_SHAPE_REGION_AUTHORITY,
    PTR_SHAPE_SCALAR_REPLACED, SlotRep, canonical_i32_locals_enabled, canonical_local_i32_slot,
    canonical_str_locals_enabled, collect_canonical_str_ineligible_locals,
    collect_closure_referenced_locals, deny_canonical_context, deny_canonical_i32,
    load_canonical_local_boxed, local_is_canonical_str, local_rep_is_canonical_i32,
    note_canonical_local, ptr_shape_context_rule_text, restore_locals,
    store_canonical_local_from_double,
};

pub(crate) use dispatch::{
    inert_math_enabled, lower_expr, lower_math_operand, math_intrinsic_operands,
    math_operand_is_proven_number,
};
pub(crate) use scalar_slot_root::{
    entry_init_load_rooted_global, root_entry_alloca, root_scalar_replaced_slot,
    root_scalar_replaced_slot_unconditional,
};
pub(crate) use shadow_slot::{
    current_closure_ptr_value, emit_shadow_slot_bind_for_local, emit_shadow_slot_clear,
    emit_shadow_slot_update_for_expr, enable_persistent_shadow_slot_for_array_alias,
    expr_is_known_non_pointer_shadow_value, root_inlined_ctor_pointer_locals,
    try_current_closure_ptr_value,
};

/// One in-flight inline-constructor return target. See
/// `FnCtx::inline_ctor_return`.
#[derive(Clone)]
pub(crate) struct InlineCtorReturn {
    /// `alloca` (as `%name`) holding the constructed instance, overwritten by
    /// an explicit `return <object>` (spec return-override). Loaded as the
    /// `new`-expression's value after the body's `after_label` block.
    pub result_slot: String,
    /// Label of the block that follows the inlined constructor body. Every
    /// `return` inside the body branches here instead of emitting `ret`.
    pub after_label: String,
    /// True for a derived class (`class X extends Y`). A derived ctor that
    /// `return`s a non-object, non-undefined value throws a TypeError; a base
    /// ctor silently ignores it and keeps `this`.
    pub is_derived: bool,
    /// Object model step 2c: the body's run of family stores in flight
    /// (`layout_read::family_run_plan`); every statement that is not a
    /// `this.k = v` store ends it.
    pub family_run: Option<crate::expr::layout_read::FamilyRun>,
    /// A run store whose value is `this.k.bind(...)` arms this (`Some(None)`);
    /// the bind call's lowering records whether the builtin ran
    /// (`function_bind::emit_bind_call`).
    pub bind_watch: Option<Option<String>>,
}

/// Per-function codegen context. Held briefly during lowering, never stored.
/// #8122: where an inline-`new` site gets its `<2 x i64>` header image from.
#[derive(Clone, Debug)]
pub enum HeaderImageSource {
    /// An entry alloca holding the module-init image global's value; each
    /// site emits its own `load <2 x i64>` from it.
    EntrySlot(String),
    /// An SSA value composed in the entry region (dominates every site).
    EntryValue(String),
}

pub(crate) struct FnCtx<'a> {
    /// The compound GetValue read of the `o.k op= v` store being lowered
    /// (`Expr::compound_get`): that read is the `UpdateGet` site, not a
    /// `Get` site, though both stand at the member's offset.
    pub compound_get: Option<*const Expr>,
    /// The for-in loops of this function: receiver local -> the entry slot
    /// of the loop fact taken beside the snapshot (`ordinary_keys::for_in_loop_fact`).
    /// Per-loop state: born zero per invocation, written at loop start.
    pub for_in_facts: std::collections::HashMap<u32, String>,
    /// The for-in snapshot locals whose deletion check this function lowered
    /// (DYNP E3d): the binding read `keys[i]` loads element `i` directly.
    pub for_in_snapshots: std::collections::HashSet<u32>,
    /// DYNP E13: the keys local of a for-in desugar (`let __keys =
    /// ForInKeys(__obj)`, immutable) -> its receiver local. Its `.length`
    /// (the desugar's one `let __n`) is the begin call's bound
    /// (`for_in.lens`), never the list's live length: the keys may be the
    /// receiver's own key list in place.
    pub for_in_keys_locals: std::collections::HashMap<u32, u32>,
    /// DYNP E13 / DYNP2 R3: the for-in loops' scratch slots by receiver local
    /// (bound, mask, key offset; see ForInSlots).
    pub for_in: crate::expr::logical_collections::for_in_live::ForInSlots,
    pub numeric_order_functions: &'a [perry_hir::Function],
    pub numeric_order_closures: &'a [(u32, Expr)],
    /// Which declarations ran before the code being lowered.
    pub initialized_lets: crate::stmt::binding_cell::InitializedLets,
    /// wpfacts slice 2: this module's elision facts (`expr/wpfacts_access.rs`).
    pub wpfacts: std::sync::Arc<crate::codegen::ElisionFacts>,
    /// Object model step 5 (case 2c): the program's key colouring
    /// (`layout_families`, `expr/layout_read.rs`).
    pub program_layouts: std::sync::Arc<crate::layout_families::ProgramLayouts>,
    /// Compile-time code selection, never a receiver lifetime proof.
    pub receiver_families: std::sync::Arc<crate::layout_families::ReceiverGroups>,
    /// `this` slots whose value is the `this` of a HIR function: (slot,
    /// function id). A `this` read is answered only while the top of
    /// `this_stack` is one of these slots (an inlined constructor pushes its
    /// own).
    pub wpfacts_this: Vec<(String, u32)>,
    /// `(this slot, class)` of each inlined `new C(…)` constructor body
    /// being lowered: while the top of `this_stack` is that slot, `this` is
    /// the instance born for `C` (`proto_constants::lower_class_holder_read`).
    pub inline_new_leaf: Vec<(String, String)>,
    /// `(this slot, class)` of the standalone constructor being lowered:
    /// while the top of `this_stack` is that slot, `this` is an instance of
    /// the class or of a class descending from it, constructed by `new` of
    /// that class or reached through `super(…)`
    /// (`proto_constants::lower_class_holder_read`).
    pub ctor_receiver: Option<(String, String)>,
    /// The standalone constructor's receiver selector, made on first use
    /// (`proto_constants::emit_receiver_class`).
    pub ctor_receiver_selector: Option<String>,
    /// Elided sites emitted so far in this function (witness site ids).
    pub wpfacts_sites: u32,
    /// (stable local, block) pairs whose receiver test already passed in
    /// that block (`wpfacts_access::tested_in_block`).
    pub wpfacts_tested: Vec<(i64, usize)>,
    /// Set while lowering the generic arm of a guarded proof (decision 150):
    /// that arm is the site's complete operation without the facts.
    pub wpfacts_off: bool,
    /// While a b1 call lowers its body's read here: that read's offset (the
    /// body module's) and its at-rest floor (`expr::rest_elems`).
    pub rest_b1: Option<(u32, Option<u32>)>,
    /// I32 at rest B2: (counter, at-rest local, scope) pairs a counter
    /// entry check proved in the floor in the loop copy being lowered
    /// (`stmt::loops::lower_counter_versions`, `expr::rest_elems`).
    pub rest_counter: Vec<(u32, u32, u32)>,
    pub program_has_worker: bool,
    pub program_has_tla: bool,
    /// See `CompileOptions::program_may_register_loader_hooks`.
    pub program_may_register_loader_hooks: bool,
    /// See `CompileOptions::performance_now_is_clock`.
    pub performance_now_is_clock: crate::codegen::PerformanceClock,
    /// See `CompileOptions::process_stdio_unlinked`.
    pub process_stdio_unlinked: crate::codegen::StdioUnlinked,
    pub program_has_thread_agents: bool,
    /// Function being built (blocks, params, registers).
    pub func: &'a mut LlFunction,
    /// Stable slug for native-region ids derived from this module.
    pub module_slug: String,
    /// Source-level function name for native-representation records. Top-level
    /// module code uses `module_init`.
    pub source_function: String,
    pub source_function_slug: String,
    /// Stable id for the labeled loop currently being lowered.
    pub active_region_id: Option<String>,
    /// Set by `stmt/byte_view_loop.rs` right before it lowers the original
    /// (fallback) copy of a versioned loop; the next for-loop lowering takes
    /// it and marks its latch (see `crate::inst::LoopTag`).
    pub byte_view_fallback_loop: bool,
    /// Full native-region fact graph collected for this lowered HIR region.
    ///
    /// Existing fields below borrow individual subgraphs for compatibility
    /// with older lowering consumers. New native-lowering decisions should
    /// prefer this structured graph so representation, range, bounds, alias,
    /// escape, shape, constants, and materialization-hazard facts stay tied
    /// to the same collector snapshot.
    pub native_facts: &'a NativeRegionFactGraph,
    /// Map from HIR LocalId → LLVM alloca pointer (e.g. `%r3`).
    pub locals: std::collections::HashMap<u32, String>,
    /// Map from HIR LocalId → static HIR Type. This is an erased TypeScript
    /// hint, not evidence about the value currently in the slot. Read it only
    /// through [`FnCtx::local_type_hint`], whose exceptional consumers are
    /// audited by `scripts/check/local_binding_type_audit.py`.
    /// Populated from function params and `Stmt::Let` declarations as they're
    /// lowered.
    pub local_types: std::collections::HashMap<u32, HirType>,
    /// Runtime-derived type/kind evidence for the value installed by a local's
    /// initializer. Unlike `local_types`, this map never receives a declared
    /// annotation or a type inferred from one.
    pub proven_local_types: std::collections::HashMap<u32, HirType>,
    /// `var` bindings whose declarator's proofs end before some later read
    /// (`collectors::var_proof_scope`, applied by `stmt::end_var_proofs`).
    pub var_proof_scopes: &'a crate::collectors::var_proof_scope::VarProofScopes,
    /// Closed World 5d (`collectors/typed_locals.rs`): body locals whose
    /// every executable write produces this type by construction and whose
    /// every read follows a write. Holds at every read, reassigned or not.
    pub typed_locals: std::collections::HashMap<u32, HirType>,
    /// Closed World 5d: the body's int32-or-NaN Number locals
    /// (`TypedLocals::code_units`); the array-key admission's char-code proof.
    pub code_unit_locals: std::collections::HashSet<u32>,
    /// Proven Array bindings no code but their construction and element /
    /// `length` reads names (`collectors::definite_init::confined`): their
    /// guarded element reads drop the per-read descriptor-layout query.
    pub confined_arrays: &'a std::collections::HashSet<u32>,
    /// Set only while the guarded element tier lowers a read whose receiver
    /// is a confined array (`index_get::with_confined_read`).
    pub confined_array_read: bool,
    /// Immutable CSE/local aliases of a property read from another local,
    /// recorded as `alias_id -> (owner_id, property)`. Guarded discriminant
    /// narrowing uses this only after proving the owner at runtime; the alias
    /// itself contributes no type evidence.
    pub guarded_discriminant_aliases: std::collections::HashMap<u32, (u32, String)>,
    /// Module-global proofs used only by cross-thread admission. These are
    /// collected from structural initializers with module-wide write
    /// invalidation; ordinary local type predicates do not consult them.
    pub module_global_proven_types: &'a std::collections::HashMap<u32, HirType>,
    /// This module's immutable-global transfer plans by LocalId. Every read of
    /// such a binding goes through `codegen::global_transfer::emit_read`.
    pub module_global_transfers:
        &'a std::collections::HashMap<u32, crate::codegen::global_transfer::GlobalTransfer>,
    /// Bindings assigned after declaration anywhere in this region.
    ///
    /// A TypeScript annotation describes the source-level contract, but an
    /// `as any` assignment can replace the runtime value with an unrelated
    /// class. Class-keyed lowering must therefore ignore `local_types` for
    /// these ids and use runtime dispatch (#6906).
    pub reassigned_locals: std::collections::HashSet<u32>,
    /// Compiler-only complete writer values for index-producing local aliases.
    pub index_alias_writers: std::collections::HashMap<u32, Vec<Expr>>,
    /// Immutable locals whose initializer is a string literal. These values
    /// can be resolved to the module's interned string global at a use site;
    /// unlike a runtime dynamic-key cache, this does not retain a movable
    /// string pointer in generated cache state.
    pub const_string_locals: std::collections::HashMap<u32, String>,
    pub const_number_locals: std::collections::HashMap<u32, f64>,
    /// Index into `func.blocks()` pointing at the block currently receiving
    /// instructions. Lowering fns update this when control flow splits.
    pub current_block: usize,
    /// True while lowering an expression statement whose resulting JS value
    /// will be discarded.
    pub discard_expr_value: bool,

    /// #7590: is the expression **currently being dispatched** one whose value
    /// is discarded — as opposed to [`Self::discard_expr_value`], which says
    /// only that the enclosing STATEMENT's value is discarded?
    ///
    /// The two are not the same, and reading the wrong one is a silent
    /// wrong-value bug. `discard_expr_value` is set once per `Stmt::Expr` and
    /// is never cleared as `lower_expr` recurses, so it is still set while
    /// lowering the operands of `sink(buf[0] = 5);` — where the store's value
    /// is very much consumed. Four sites read it as if it meant this field and
    /// returned `0.0`, making a typed-array store used as an expression
    /// evaluate to `0` instead of the assigned value (ES2024 §13.15.2).
    ///
    /// This one is **taken** (`mem::take`) at the top of
    /// [`dispatch::lower_expr`], so it reaches exactly one expression — the one
    /// the statement is made of — and every operand lowered beneath it reads
    /// `false`, but for an operand whose value would only be that discarded
    /// value: `&&`, `||`, `??`, `?:` and `,` set it again for that operand, and
    /// `void` sets it always. Handlers that need it receive it as a parameter
    /// rather than reading the field, because they consult it *after* lowering
    /// their operands, by which point the field has been taken again.
    pub discard_this_expr: bool,
    /// SNAP census frame: the two innermost expressions `lower_expr` is
    /// lowering, saved and restored by each lowering. A `process.env` /
    /// `process.argv` read takes its census kind from its own parent
    /// (`snap_env_site`, `snap_argv_site`).
    pub snap_lowering: snap_env_site::Lowering,
    /// A chunked literal birth's own arguments are being lowered
    /// (`literal_chunks`): a chunked argument is the birth's `undefined`
    /// fill, and anywhere else it is an invariant violation.
    pub literal_chunk_fill: bool,
    /// A condition consumer is lowering a call and can consume an `i1`
    /// truthiness result directly. Guarded user-method dispatch uses this to
    /// keep the statically-resolved arm's constructively-Boolean result native
    /// while applying full `js_is_truthy` semantics to the dynamic override
    /// arm. A relational compare's dynamic diamond publishes its arms' `i1`
    /// the same way (R-COND-I1). The ordinary JSValue result remains
    /// available for every other use.
    pub truthy_call_result_requested: bool,
    /// `(canonical boxed result, native truthiness)` published by the
    /// outermost call lowering that honored `truthy_call_result_requested`.
    /// The consumer compares the boxed SSA name with the expression result,
    /// so a nested argument/receiver call can never be mistaken for the call
    /// whose truthiness was requested.
    pub pending_truthy_call_result: Option<(String, String)>,
    /// HIR FuncId → LLVM function name. Resolved at the top of
    /// `compile_module` so `FuncRef(id)` calls know what to emit.
    pub func_names: &'a std::collections::HashMap<u32, String>,
    /// Module-wide string literal pool. Disjoint borrow from `func` because
    /// it lives in `codegen.rs` as a separate variable, not inside the
    /// LlModule that `func` was derived from. See `crate::strings` for the
    /// design rationale.
    pub strings: &'a mut StringPool,
    /// Stack of loop targets for `break` / `continue` lowering. Each entry is
    /// `(continue_label, break_label, try_depth_at_entry)`, pushed on loop
    /// entry, popped on exit; innermost loop on top. `for`: continue → update
    /// block, break → exit; `while`/`do-while`: continue → cond, break → exit.
    ///
    /// The third field is `ctx.try_depth` at loop entry, so a `break`/`continue`
    /// out of open `try` frames emits a matching `js_try_end` per exited frame
    /// on WASI (like `Stmt::Return`), keeping its setjmp handler stack
    /// balanced; landing-pad targets emit nothing. Without
    /// it, a state-machine suspend (lowered to a `break` out of the dispatch
    /// loop's real `try`) leaked a slot per awaited try/catch (panic at 128).
    pub loop_targets: Vec<(String, String, usize)>,
    /// Map from label name → (continue_label, break_label, try_depth_at_entry).
    /// Populated by `Stmt::Labeled` when the body is a loop; read by
    /// `Stmt::LabeledBreak`/`LabeledContinue`. Third field balances try frames
    /// as in `loop_targets`.
    pub label_targets: std::collections::HashMap<String, (String, String, usize)>,
    /// Pending labels set by enclosing `Stmt::Labeled` nodes just before
    /// lowering the body. A label *chain* like `outer: inner: for (...)`
    /// stacks both labels here (outer pushed first, then inner) before the
    /// loop is reached. The next loop/switch that runs consumes *all* of
    /// them and registers each in `label_targets`, so `break outer` /
    /// `continue inner` both resolve to that same loop's blocks. Stored
    /// outermost-first; the innermost label is `.last()`.
    pub pending_labels: Vec<String>,
    /// A label that only names its loop's region: no `break`/`continue`
    /// targets it (`Stmt::Labeled` checked). It is NOT a pending label, so
    /// every loop tier lowers the loop exactly as without the label; the
    /// generic loop lowerings read it (by the loop's body address) only to
    /// tag their latch with the region ID. A label never changes codegen.
    pub region_only_label: Option<(String, usize)>,
    /// Map from class name → HIR Class definition. Built once in
    /// `compile_module` from `hir.classes`. Used by `Expr::New` to look up
    /// the field count, constructor body, and (eventually) method table.
    pub classes: &'a std::collections::HashMap<String, &'a perry_hir::Class>,
    /// `classes` and `methods` inverted: subclasses per class and declaring
    /// classes per method name (`codegen::class_hierarchy`).
    pub class_hierarchy: &'a crate::codegen::class_hierarchy::ClassHierarchy,
    /// Map from interface name → HIR Interface definition. Built once
    /// from `hir.interfaces` and threaded via `cross_module.interfaces`.
    /// Consulted by `static_type_of` / `receiver_class_name` so a
    /// `PropertyGet` whose receiver is interface-typed (e.g.
    /// `s.pending` where `s: State` and `State` is an interface with
    /// `pending: number[]`) resolves to the property's declared type.
    /// Without this, the array fast-path in `lower_array_method` and
    /// the `arr.length = N` setter path silently fall through to
    /// generic dispatch — see issue #655.
    pub interfaces: &'a std::collections::HashMap<String, perry_hir::Interface>,
    /// Stack of `this` slot pointers — set when lowering inside a class
    /// constructor body. `Expr::This` loads from the top entry.
    pub this_stack: Vec<String>,
    /// Per-inlined-constructor flag slots used by `super()`. A successful
    /// super-constructor return binds derived `this` exactly once; a second
    /// successful call must throw before instance elements run again.
    pub super_called_stack: Vec<this_super_call::SuperBinding>,
    /// The outermost standalone derived-constructor binding was also exposed
    /// to nested arrow functions through the runtime binding stack.
    pub shared_super_scope_active: bool,
    /// This separately-emitted closure captures lexical `this` from a derived
    /// constructor and must consult that constructor's shared TDZ cell:
    /// `Some(class id)` of the constructor's class (0 when it has none), which
    /// with the captured receiver names that constructor's activation.
    pub lexical_this_uses_derived_binding: Option<u32>,
    /// Stack of lexical `new.target` slot pointers. Arrow closures that
    /// reference `new.target` capture the enclosing value here.
    pub new_target_stack: Vec<String>,
    /// Stack of class names currently being lowered. Pushed when entering
    /// a constructor body. `Expr::SuperCall` looks at the top entry to
    /// find the parent class's constructor to inline. Same depth as
    /// `this_stack` (one entry per nested `new`).
    pub class_stack: Vec<String>,
    /// True while lowering the body of a STATIC class member (method, static
    /// accessor, static computed member) — i.e. a body compiled by
    /// `compile_static_method`, whose `this` slot holds the CLASS
    /// CONSTRUCTOR, not an instance.
    ///
    /// `class_stack` names the owning class in a static body too (it is what
    /// `super.x` resolves against), and `receiver_class_name(Expr::This)`
    /// reads `class_stack.last()`. That answer is right for an instance
    /// method and wrong here: a static body's `this` is the constructor
    /// function object, never an instance of the class.
    /// Lowerings that turn a proven receiver class into an INSTANCE-shaped
    /// access — anything that strips the NaN-box to a raw `ObjectHeader*`, or
    /// loads a packed field slot — must consult this flag before trusting
    /// `Expr::This` (#9369).
    pub in_static_member: bool,
    /// The local an instance method binds its [[HomeObject]] to (the HIR
    /// `let __perry_method_home = ClassMethodHome { class_stack.last(), .. }`
    /// that `class_home::finish` puts first in the body). `super.m(...)`
    /// through it is the class's home, so `super_method` can prove the call.
    /// `(id, true)`: every read of it is such a proven call, so the binding
    /// itself is not emitted (`super_method::elided_method_home`).
    pub method_home_local: Option<(u32, bool)>,
    /// Method registry: `(class_name, method_name) → LLVM function name`.
    /// Built by `compile_module` from `hir.classes[*].methods`. Used by
    /// `lower_call` to dispatch `obj.method(args)` to the right
    /// `perry_method_<class>_<name>` function.
    pub methods: &'a std::collections::HashMap<(String, String), String>,
    /// Module-level globals: `LocalId → global symbol name (without @)`.
    /// Built by `compile_module` from top-level `Stmt::Let` declarations
    /// in `hir.init`. Used by `LocalGet`/`LocalSet`/`Update`/`Stmt::Let`
    /// — when a local id is in this map, it refers to a module-level
    /// `internal global double 0.0` instead of a stack alloca, so the
    /// value is visible to all functions in the module (essential for
    /// patterns like `let failures = 0; function eq() { failures++; }`).
    pub module_globals: &'a std::collections::HashMap<u32, String>,
    /// Imported function name → source module's symbol prefix. Used by
    /// `ExternFuncRef` lowering in `lower_call` to generate scoped
    /// cross-module calls.
    pub import_function_prefixes: &'a std::collections::HashMap<String, String>,
    /// Issue #678: Imported function name → original export name in the
    /// origin module. Set when the import traverses a re-export rename
    /// (`export { default as render } from './render.js'`). Looked up at
    /// every `perry_fn_<source_prefix>__<suffix>` construction site to
    /// pick the right suffix. Absent entries (the common case) mean the
    /// origin name matches the consumer's imported name; callers should
    /// treat a missing entry as identity by calling
    /// `import_origin_suffix(import_function_origin_names, name)`.
    pub import_function_origin_names: &'a std::collections::HashMap<String, String>,
    /// Issue #678 followup: Imported function name → module specifier for
    /// imports that resolved to a `ModuleKind::Interpreted` (V8-fallback)
    /// module. When a name is present here, every codegen site that
    /// would otherwise form `perry_fn_<src>__<name>` routes through the
    /// runtime bridge `js_call_v8_export(specifier, name, args, argc)`
    /// instead — there is no native symbol to call. Sparse map; absent
    /// entries (the common case) mean the import resolves natively.
    pub import_function_v8_specifiers: &'a std::collections::HashMap<String, String>,
    /// Issue #841: Named-import → `(submodule_key, exported_name)` map
    /// for the five Node submodules Perry recognizes but has no
    /// perry-stdlib / compiled-source backing for —
    /// `node:timers/promises`, `node:readline/promises`,
    /// `node:stream/promises`, `node:stream/consumers`, `node:sys`.
    /// The `Expr::ExternFuncRef` value-form catch-all probes this BEFORE
    /// falling to the `TAG_TRUE` sentinel and, when hit, emits a call to
    /// `js_node_submodule_export_as_function(submod_bytes, submod_len,
    /// name_bytes, name_len)` so `typeof X === "function"` holds.
    pub import_function_node_submodule: &'a std::collections::HashMap<String, (String, String)>,
    /// Issue #841 companion: Local namespace alias → submodule key for
    /// `import * as ns from "node:<submod>"`. Codegen's namespace
    /// lowering paths route through
    /// `js_node_submodule_namespace(submod_bytes, submod_len)` so the
    /// namespace value reports `typeof === "object"` and per-property
    /// accesses (`ns.X`) read the same function singletons named
    /// imports produce.
    pub namespace_node_submodules: &'a std::collections::HashMap<String, String>,
    /// Issue #678 followup (namespace branch): see
    /// `CompileOptions::namespace_v8_specifiers`. Local namespace alias →
    /// V8 module specifier for `import * as ns from "<v8-module>"`. When
    /// `ns.member(args)` is lowered and the namespace local appears here,
    /// codegen emits a `js_call_v8_export(specifier, member, args, argc)`
    /// bridge call instead of falling to the `double_literal(0.0)` stub.
    /// Unblocks ramda (`import * as R`), date-fns, jose, effect — packages
    /// where consumers use a wildcard namespace for ergonomics but the
    /// source module fell back to V8.
    pub namespace_v8_specifiers: &'a std::collections::HashMap<String, String>,
    /// Closure capture map: when lowering inside a closure body, this
    /// holds `LocalId → capture_index`. `LocalGet`/`LocalSet`/`Update`
    /// of an id in this map routes through the runtime
    /// `js_closure_get/set_capture_f64(this_closure, idx)` calls
    /// instead of an alloca slot.
    pub closure_captures: std::collections::HashMap<u32, u32>,
    /// Inside a closure body, the LLVM SSA value name for the current
    /// closure pointer (`%this_closure`). `Expr::LocalGet` of a captured
    /// id uses this as the first arg to `js_closure_get_capture_bits`.
    ///
    /// Prefer [`current_closure_ptr_value`] over reading this directly — the
    /// raw SSA parameter is NOT a GC root and goes stale the moment a
    /// relocating collection runs inside the body (#7055).
    pub current_closure_ptr: Option<String>,
    /// Inside a closure body, the entry-block alloca holding the NaN-boxed
    /// `%this_closure` pointer, bound to a shadow-stack slot so the moving
    /// collector marks AND rewrites it (#7055).
    ///
    /// `%this_closure` itself lives only in a register, and the copying minor
    /// at a loop back-edge poll (`js_gc_loop_safepoint`) runs with precise
    /// roots and no conservative stack scan — so a closure relocated mid-body
    /// left every later `js_closure_get_capture_bits` reading recycled
    /// from-space memory, silently returning 0 and turning every capture
    /// read/write into a no-op. Reload through this slot at every capture
    /// access instead.
    pub current_closure_slot: Option<String>,
    /// The iter-result pair of a plain-async step (`step_cells`).
    pub(crate) step_cells: Option<step_cells::StepCells>,
    /// Map from (enum_name, member_name) → enum value. Built once in
    /// `compile_module` from `hir.enums`. Used by `Expr::EnumMember`
    /// to lower enum references to constants.
    pub enums: &'a crate::EnumTable,
    /// Whether the enclosing function is `async`. When true, every
    /// `Stmt::Return(value)` wraps `value` in `js_promise_resolved`
    /// before returning, so callers can `await` the result.
    pub is_async_fn: bool,
    /// Whether `this` reads should preserve exact strict-mode receiver values.
    pub is_strict_fn: bool,
    /// Static class fields: `(class_name, field_name) → llvm global
    /// symbol`. Built once in `compile_module`. Used by
    /// `Expr::StaticFieldGet/Set` to load/store the global.
    pub static_field_globals: &'a std::collections::HashMap<(String, String), String>,
    /// Per-class id for object headers. Each user class gets a
    /// unique non-zero id (anonymous objects use 0). Used by
    /// `lower_new` and the virtual method dispatch helper.
    pub class_ids: &'a std::collections::HashMap<String, u32>,
    /// Per-class `keys_array` global variable names. Each entry is
    /// `class_name → @perry_class_keys_<modprefix>__<sanitized_class>`.
    /// Built once at module init via `js_build_class_keys_array` and
    /// stored in the global. `compile_new` looks up the class here
    /// and emits a direct global load + `js_object_alloc_class_inline_keys`
    /// call (skipping the SHAPE_CACHE lookup AND the
    /// `js_object_alloc_class_with_keys` runtime function entirely on
    /// the hot allocation path). When a class is missing from this
    /// map, `compile_new` falls back to the slower
    /// `js_object_alloc_class_with_keys` path.
    pub class_keys_globals: &'a std::collections::HashMap<String, String>,
    /// Issue #26 / #321: authoritative total inline-field count per class,
    /// matching the keys-array length the `class_keys_globals` global holds.
    /// `lower_new` prefers this over the name-keyed `ctx.classes` field-count
    /// walk, which mis-resolves same-named cross-module parents (effect's
    /// `Type` in SchemaAST.ts vs ParseResult.ts).
    pub class_field_counts: &'a std::collections::HashMap<String, u32>,
    pub anon_key_adds: &'a std::collections::HashMap<String, std::collections::BTreeSet<String>>,
    /// Issue #26 / #321: authoritative root→leaf ancestor chain per class
    /// (prefix-disambiguated). `apply_field_initializers_recursive` uses this
    /// to write the correct inherited fields instead of walking the name-keyed
    /// `ctx.classes` chain (which mis-picks same-named cross-module parents).
    pub class_init_chains:
        &'a std::collections::HashMap<String, Vec<(String, Vec<perry_hir::ClassField>)>>,
    /// #8122: per-class inline-`new` header-image globals, see
    /// `CrossModuleCtx::class_header_images`.
    pub class_header_image_globals: &'a std::collections::HashMap<String, (String, u64, u32)>,
    /// `CrossModuleCtx::class_birth_reps` (keys global -> birth rep, T1).
    pub class_birth_reps: &'a std::collections::HashMap<String, u64>,
    /// Imported class constructor metadata, keyed by effective imported class name.
    pub imported_class_ctors: &'a std::collections::HashMap<String, crate::codegen::ImportedCtor>,
    /// Per-function param signature: `(declared_param_count,
    /// has_rest_param)`. Used by FuncRef call sites to know whether
    /// to bundle trailing arguments into a rest array.
    pub func_signatures: &'a std::collections::HashMap<u32, (usize, bool, bool)>,
    /// Function declarations where Perry appended a synthetic trailing
    /// `arguments` binding. Unlike a real rest parameter, it must receive
    /// every actual argument while fixed parameters still receive their
    /// normal positional values.
    pub func_synthetic_arguments: &'a std::collections::HashSet<u32>,
    /// Refs #915 (gap 3 / #321 follow-up): factory functions in THIS
    /// module — those whose body unconditionally returns a `ClassRef`
    /// (or transitively returns another such factory). Maps function
    /// id → produced class name. Lets `lower_call`'s static-method
    /// dispatch tower recognise `Literal(...).pipe(...)` (where
    /// `Literal` is a factory) and route the `.pipe` lookup through
    /// the produced class's static methods, matching the post-#912
    /// `Cls = make(); Cls.pipe(...)` shape.
    pub func_returns_class: &'a std::collections::HashMap<u32, String>,
    /// LocalIds that must be stored in heap boxes (`js_box_alloc_bits`)
    /// instead of stack allocas. A local gets boxed when at least
    /// one closure captures it AND it's written to (either by the
    /// enclosing function or inside a closure). Boxing guarantees
    /// that all readers — inc()/get() on a shared counter, for
    /// instance — observe each other's writes. See `collect_boxed_
    /// vars` for the detection rule.
    ///
    /// For ids in this set:
    /// - Stmt::Let allocates a box via `js_box_alloc_bits(init_bits)` and
    ///   stores the box pointer (i64) in a local alloca slot.
    /// - LocalGet reads the slot, unboxes, and calls `js_box_get_bits`.
    /// - LocalSet/Update reads the slot, unboxes, and calls
    ///   `js_box_set_bits`.
    /// - Closure creation captures the box pointer directly so
    ///   the closure body sees the same storage.
    pub boxed_vars: std::collections::HashSet<u32>,
    /// LocalIds whose slot+box was allocated up-front via `Stmt::
    /// PreallocateBoxes` (issue #569). When a later `Stmt::Let` is
    /// processed for an id in this set, codegen skips the slot/box
    /// allocation and just `js_box_set_bits`s the init value into the
    /// pre-allocated box. The id is added to `boxed_vars` automatically
    /// so subsequent `LocalGet`/`LocalSet`/`Update` go through the box.
    pub prealloc_boxes: std::collections::HashSet<u32>,
    /// LocalIds whose pre-allocated box was seeded with the TAG_TDZ sentinel
    /// (Temporal Dead Zone) via `Stmt::PreallocateTdzBoxes` rather than
    /// `undefined`. A read of one of these boxes before its `Stmt::Let` runs
    /// throws a spec ReferenceError (enforced in the runtime `js_box_get_bits`
    /// choke point). The `Stmt::Let` arm consults this set so a no-init
    /// declaration (`let x;`) still clears the sentinel to `undefined`.
    pub tdz_boxes: std::collections::HashSet<u32>,
    /// Compiler-private async/generator control locals whose closure-shared
    /// storage is a primitive heap cell instead of a generic JSValue box.
    /// These ids are emitted by Perry's generator transform, not user source:
    /// `__gen_state` / `__gen_pending_type` use i32 cells, while
    /// `__gen_done` / `__gen_executing` use boolean cells.
    pub compiler_private_async_i32_control_locals: &'a std::collections::HashSet<u32>,
    pub compiler_private_async_i1_control_locals: &'a std::collections::HashSet<u32>,
    /// Module-wide scope context object groups (`crate::scope_env`).
    pub scope_map: &'a crate::scope_env::ScopeMap,
    /// Module-wide untyped string accumulators
    /// (`collectors::string_accumulator_locals`): selected for the in-place
    /// self-append and demoted on ordinary reads, like a declared `string`.
    pub string_accumulator_locals: &'a crate::collectors::StringAppendLocals,
    /// Module-wide contents-stable bindings
    /// (`collectors::contents_stable_bindings`): the only bindings that may
    /// keep a proof about their object's contents (`admits_contents_proof`).
    pub contents_stable_bindings: &'a std::collections::HashSet<u32>,
    /// Module-wide option-stable bindings
    /// (`collectors::option_stable_bindings`): a bound option literal is read
    /// at compile time only for these (`option_object_locals`).
    pub option_stable_bindings: &'a std::collections::HashSet<u32>,
    /// Empty-literal bindings a later loop pushes into
    /// (`collectors::loop_pushed_arrays`): their `[]` is born with the larger
    /// append reserve.
    pub loop_pushed_arrays: &'a crate::collectors::PushedArrays,
    /// Set by `lower_let` while it lowers such a binding's `[]` initializer:
    /// the slots the birth reserves (0: the plain empty birth), from the
    /// facts (`ElisionFacts::list_capacities`) or the collector's sixteen.
    pub pushed_array_birth: u64,
    /// Set while lowering a read of `id` that cannot hand the string anywhere
    /// (`<id>.length`, a comparison operand, a test, the receiver of a
    /// receiver-free string method): it skips the sole-owner mark
    /// (`literals_vars::demote_extracted_string_binding`).
    pub non_escaping_read_of: Option<u32>,
    /// The same for a read of an imported binding its module appends to.
    pub non_escaping_import: Option<String>,
    /// Closure rest param index: closure `FuncId` → index of the rest
    /// parameter. Built once in `compile_module` from the collected
    /// closures. Used by the closure call site in `lower_call` to
    /// bundle trailing arguments into an array before calling
    /// `js_closure_callN`.
    pub closure_rest_params: &'a std::collections::HashMap<u32, usize>,
    /// LocalId → closure FuncId mapping. Populated in `Stmt::Let`
    /// when the init expression is `Expr::Closure { func_id, .. }`.
    /// Used by the closure call site in `lower_call` to look up the
    /// callee's rest param info from `closure_rest_params`.
    pub local_closure_func_ids: std::collections::HashMap<u32, u32>,
    /// Bindings whose closure identity holds with `FuncRef` strength (#7170
    /// R1's single-binding fact: one `Let`, never written anywhere, never
    /// rebound). A call through one of these needs NO runtime identity guard.
    pub guard_free_closure_bindings: std::collections::HashSet<u32>,
    /// LocalId → closure declared parameter count. Paired with
    /// `local_closure_func_ids` for guarded direct closure calls: direct
    /// calls only fire when the static arity exactly matches the call site.
    pub local_closure_param_counts: std::collections::HashMap<u32, usize>,
    /// Nullable code pointers resolved once from immutable method callback
    /// parameters, indexed by callback local (including exact const aliases)
    /// and call arity.
    pub resolved_plain_callback_targets: std::collections::HashMap<(u32, usize), String>,
    /// The entry slot of a target above whose binding this body declares (a
    /// local of a generator or async state machine is a capture of the resumed
    /// body). The target is that of the value the body entered with, so the
    /// slot is null from the declaration on (`forget_entry_callees`).
    pub entry_callee_slots: std::collections::HashMap<(u32, usize), String>,
    /// Nullable compiler-private callback targets whose guarded cold arms
    /// poison a versioned loop before they can run user code.
    pub resolved_versioned_loop_callback_targets: std::collections::HashMap<(u32, usize), String>,
    /// This is an internal clone of a compiler-proven direct arrow body. Its
    /// boxed capture slots were installed through
    /// `js_closure_set_box_capture_ptr`, so captured-box accesses may use the
    /// raw helpers. Public and dynamically dispatched closure bodies keep the
    /// defensive runtime registry validation.
    pub trusted_box_captures: bool,
    /// Only the transformed synchronous resume body owns direct mutable state captures.
    pub fixed_generator_state: bool,
    /// The owner stays rooted; only capture addressing adds the frame offset.
    pub private_resume_frame: bool,
    pub private_async_resume_frame: bool,
    /// Resume-local copies of the private controls (see resume_locals.rs).
    pub resume_locals: Option<resume_locals::ResumeLocals>,
    /// Stack context supplied only to a compiler-private versioned-loop
    /// callback clone. Its cold arms record the exact resume index and poison
    /// the caller's private counter before executing observable fallback code.
    pub versioned_loop_deopt_context: Option<String>,
    /// Raw box capture pointers loaded once in the entry block of a
    /// compiler-private exact-arrow clone. The capture slots are immutable,
    /// and a live exact capture edge keeps each box cell alive and non-moving
    /// for the invocation, so these SSA values remain valid across safepoints
    /// even though the closure object itself may relocate.
    pub trusted_box_capture_ptrs: std::collections::HashMap<u32, TrustedBoxCapturePtr>,
    /// R-SCOPE-BASE-ROOT: a closure body's captured scope object bases, by
    /// capture index, loaded once at entry into a frame root
    /// (`closure_capture_cells::cache_scope_bases`). `scope_env::access::load_base`
    /// reads these instead of the closure's capture slot.
    pub scope_capture_bases: std::collections::HashMap<u32, String>,
    /// Cell roots a statement of an enclosing (or the current) statement
    /// list initialized, so a closure born below needs no birth check for them
    /// (`crate::stmt::binding_cell`).
    pub ready_cell_roots: crate::stmt::binding_cell::ReadyCellRoots,
    /// Immutable local aliases of same-module function declarations.
    /// Calling one is semantically the same as calling its `FuncRef` directly;
    /// retain the runtime function object in the local for identity/property
    /// observations, but bypass closure dispatch at call sites.
    pub local_func_ref_ids: std::collections::HashMap<u32, u32>,
    /// LocalId → compile-time options object fields for immutable locals
    /// initialized from object literals / anonymous-shape literals. This lets
    /// native constructor lowering read `const init = {...}; new Request(url,
    /// init)` with the same field extractor used for inline object literals.
    /// `None`: a bound option literal code may write before a call reads it
    /// (not option-stable): a call reads it from the object at run time, and
    /// a call that only reads a literal refuses it.
    pub option_object_locals: std::collections::HashMap<u32, Option<Vec<(String, Expr)>>>,
    /// Immutable locals initialized directly by an ordinary object allocation
    /// (literal, spread, or a completely proven literal constructor). This
    /// structural provenance excludes factory return
    /// overrides and array-growth forwarding; it is not an erased type claim.
    pub object_literal_locals: std::collections::HashSet<u32>,
    /// Immutable locals whose initializer is a builtin collection the
    /// compiler itself allocates (`new Map(...)`, `new Set(...)`): a
    /// representation fact by construction, the static kind proof that
    /// selects a kind-typed runtime entry (`collection_receiver`).
    pub constructed_kind_locals:
        std::collections::HashMap<u32, crate::expr::collection_receiver::ConstructedKind>,

    // ── Cross-module import plumbing (Phase F) ──────────────────────
    /// Locals that are namespace imports (`import * as X from "./mod"`).
    /// Codegen uses this to know that `X.foo()` should be dispatched as
    /// a cross-module call rather than an object method call.
    pub namespace_imports: &'a std::collections::HashSet<String>,
    pub namespace_source_prefixes: &'a std::collections::HashMap<String, String>,
    pub deferred_namespace_imports: &'a std::collections::HashSet<String>,
    /// Issue #680: per-namespace member resolution. Keyed by
    /// `(namespace_local_name, member_name)` → `source_prefix`. Consulted
    /// by namespace member access lowering to disambiguate when the same
    /// export name appears in multiple `import * as X / Y` sources.
    pub namespace_member_prefixes: &'a std::collections::HashMap<(String, String), String>,
    /// #7189: `(namespace local, member)` pairs whose member is another
    /// module's namespace object rather than a binding. See the doc on
    /// `CompileOptions::namespace_member_nested`.
    pub namespace_member_nested: &'a std::collections::HashSet<(String, String)>,
    /// `CompileOptions::cjs_interop_namespaces`.
    pub cjs_interop_namespaces: &'a std::collections::HashSet<String>,
    /// Issue #5924: per-namespace origin-name resolution. Keyed by
    /// `(namespace_local_name, member_name)` → `origin_name`. Consulted
    /// before `import_function_origin_names` when computing the symbol
    /// suffix for a namespace-member access, so a re-export rename in one
    /// namespace can't clobber another namespace's unrenamed member of the
    /// same name.
    pub namespace_member_origin_names: &'a std::collections::HashMap<(String, String), String>,
    /// FuncIds of locally-defined async functions in this module.
    /// Used by `is_promise_expr` to recognize that `let p = asyncFn();`
    /// produces a Promise so subsequent `p.then(cb)` chains route
    /// through `js_promise_then` instead of `js_native_call_method`.
    pub local_async_funcs: &'a std::collections::HashSet<u32>,
    /// Locally-defined generator wrapper FuncIds after generator lowering.
    /// Used by direct `FuncRef` calls to re-link returned iterator objects to
    /// the same closure-cached prototype that `g.prototype` reads expose.
    pub local_generator_funcs: &'a std::collections::HashSet<u32>,
    /// The subset of `local_generator_funcs` that are sync (fixed-state)
    /// generator wrappers: their birth (`js_generator_create`) already links
    /// the instance to its function's prototype, so a direct call needs no
    /// call-site relink.
    pub fixed_generator_funcs: &'a std::collections::HashSet<u32>,
    /// FuncIds of source-`async` closures CPS-rewritten into async-step
    /// state machines (the rewrite clears `Expr::Closure.is_async`) — see
    /// `CrossModuleCtx::async_step_closures` (#6185). Used by the
    /// perry/thread worker-closure safety check.
    pub async_step_closures: &'a std::collections::HashSet<u32>,
    /// FuncIds whose body reads dynamic `this` — see
    /// `CrossModuleCtx::funcs_reading_dynamic_this` (#3576).
    pub funcs_reading_dynamic_this: &'a std::collections::HashSet<u32>,
    /// `CrossModuleCtx::funcs_counting_arguments`.
    pub funcs_counting_arguments: &'a std::collections::HashSet<u32>,
    /// Type alias map (name → Type) aggregated from all modules. Used
    /// to resolve `Named` types in function signatures and dispatch.
    pub type_aliases: &'a crate::TypeAliases,
    /// Imported function parameter counts, keyed by function name.
    /// Used for rest-param bundling on cross-module calls.
    pub imported_func_param_counts: &'a std::collections::HashMap<String, usize>,
    /// Issue #608 — imported function names with a trailing `...rest`
    /// parameter. The cross-module call site uses this to pack trailing
    /// args into a real rest array before the call.
    pub imported_func_has_rest: &'a std::collections::HashSet<String>,
    /// #1816 — imported functions whose trailing param is the synthesized
    /// `arguments` rest; the cross-module call bundles ALL args into it.
    pub imported_func_synthetic_arguments: &'a std::collections::HashSet<String>,
    pub imported_func_rest_and_arguments: &'a std::collections::HashSet<String>,
    /// `CompileOptions::imported_func_receivers`.
    pub imported_func_receivers:
        &'a std::collections::HashMap<String, crate::codegen::ExportReceiver>,
    /// Imported function return types, keyed by local function name.
    /// Used for type-aware dispatch on cross-module call results.
    pub imported_func_return_types: &'a std::collections::HashMap<String, perry_hir::types::Type>,
    /// Per-method explicit param counts, keyed by `(class_name, method_name)`.
    /// Built from BOTH local `hir.classes` AND `opts.imported_classes`.
    /// `lower_call.rs` dispatch sites use this to pad missing trailing args
    /// with TAG_UNDEFINED so the callee's default-param desugaring fires
    /// correctly. See issue #235 for the failure mode.
    pub method_param_counts: &'a std::collections::HashMap<(String, String), usize>,
    /// Closes #484: per-`(class, method)` rest-parameter flag. Used by
    /// `lower_call.rs`'s static / dynamic dispatch arms to bundle
    /// trailing args into a `js_array_alloc(n)` rest array when the
    /// method's last declared param is `...rest`. Without this
    /// information the call site emits `args.len()` doubles and the
    /// callee's `args` ends up as raw uninitialized stack-slot
    /// junk — `args.length` then panics with "Cannot read properties
    /// of undefined". Same shape as `func_signatures`'s `has_rest`
    /// bit but for class-method dispatch.
    pub method_has_rest: &'a std::collections::HashMap<(String, String), bool>,
    /// Subset of `method_has_rest` whose trailing rest-shaped slot is the
    /// compiler-synthesized `arguments` binding and therefore receives every
    /// actual argument.
    pub method_has_synthetic_arguments: &'a std::collections::HashMap<(String, String), bool>,
    /// Methods whose producer emitted a scalar `arguments.length` direct ABI.
    pub method_arguments_length_only: &'a std::collections::HashMap<(String, String), bool>,
    /// Whole-program exported object-literal candidates for dynamic receiver
    /// calls. See `CompileOptions::object_literal_method_candidates`.
    pub object_literal_method_candidates:
        &'a std::collections::HashMap<String, Vec<crate::ObjectLiteralMethodCandidate>>,
    /// FFI manifest: `name -> (params, return)` from `package.json`
    /// `nativeLibrary.functions`. Descriptors use the shared native-library
    /// ABI vocabulary. `lower_call` consults
    /// this at native-library call sites so handle-returning functions
    /// (`*mut View`-typed C entries) declare an `i64` LLVM return type that
    /// reads the C ABI's `x0` register. Without it, the call defaults to
    /// `double` (reads `d0`) and observes 0 instead of the real handle.
    pub ffi_signatures: &'a std::collections::HashMap<
        String,
        (
            Vec<perry_api_manifest::NativeAbiType>,
            perry_api_manifest::NativeAbiType,
        ),
    >,
    /// Issue #5621: ergonomic camelCase binding → manifest `js_<pkg>_*`
    /// symbol. `try_lower_extern_func_call` rewrites the binding through
    /// this map so a camelCase native-library export routes to its real
    /// FFI symbol and the `ffi_signatures` lookups above hit.
    pub ffi_aliases: &'a std::collections::HashMap<String, String>,
    /// Per-module map: local class/binding name → import source spec.
    /// Used by `lower_builtin_new` to disambiguate ambiguously-named
    /// built-in constructors. See issue #602.
    pub imported_class_sources: &'a std::collections::HashMap<String, String>,
    /// Per-module alias → original imported export name (renamed named imports
    /// and the native SQLite default constructor). Used by `lower_new` to recover the canonical built-in constructor
    /// name when a bundle aliases the import (`import { AsyncLocalStorage as xQ5
    /// }`). See `CompileOptions::imported_class_original_names`.
    pub imported_class_original_names: &'a std::collections::HashMap<String, String>,
    /// Number of currently-open `try { ... }` blocks at the current
    /// lowering position. Incremented before lowering a try body,
    /// decremented after. A compile-time fact on every target: the fast
    /// tiers refuse to keep state outside the real slots under a handler of
    /// this function, and an async function's `throw` rejects only outside
    /// one. On WASI (setjmp transport) `Stmt::Return`/`break`/`continue` also
    /// emit `js_try_end()` this many times before leaving, so the runtime's
    /// handler stack stays balanced; a landing-pad `try` has nothing to pop
    /// (`stmt::try_stmt::emit_try_end`).
    pub try_depth: usize,

    /// Action scopes of the derived-constructor `super()` binding brackets
    /// this function opened inside one of its own handlers, innermost last
    /// (`stmt::eh_actions`; one entry per open bracket, `none()` when the
    /// bracket needed no scope).
    pub derived_super_closes: Vec<crate::stmt::eh_actions::EhActionScope>,

    /// Stack of in-flight inline-constructor return targets. When a class
    /// constructor body is inlined at a `new C(...)` site (see
    /// `lower_call/new.rs`), an explicit `return` inside that body must NOT
    /// emit a function-level `ret` (that would terminate the *enclosing*
    /// function). Instead `Stmt::Return` stores the spec return-override
    /// result into `result_slot` and branches to `after_label`; the
    /// new-expression then loads `result_slot` as its value. One entry per
    /// nested inline ctor; the innermost (`last()`) governs a `return`.
    pub inline_ctor_return: Vec<InlineCtorReturn>,
    /// The receiver run in flight (`layout_read::RecvRun`).
    pub recv_run: Option<crate::expr::layout_read::RecvRun>,
    /// The by-name store being lowered was a 2c member of the run
    /// (`layout_read::RunTransparency::Store`).
    pub recv_run_store_member: bool,
    /// The run of `this` stores in flight in an ordinary function
    /// constructor's body (`layout_desc::function_families::run_arm`).
    pub fn_ctor_run: Option<crate::expr::layout_read::FamilyRun>,

    /// Cross-module function declarations to add to `LlModule` after
    /// lowering finishes. Each entry is `(llvm_name, return_type, param_types)`.
    /// Pushed by `lower_call` whenever it emits a `call @perry_fn_<src>__<name>`,
    /// drained by the caller (compile_function/method/closure/module_entry)
    /// once the `&mut LlFunction` borrow on `LlModule` is released.
    ///
    /// This replaces the old pre-walker (`collect_extern_func_refs_in_*`)
    /// which had to mirror the entire HIR Expr/Stmt grammar to find every
    /// cross-module call. Lazy emission tracks declares at the actual
    /// emission point so any path the lowering reaches automatically gets
    /// its declare — no walker to keep in sync.
    pub pending_helpers: Vec<LlFunction>,
    /// Entry-proved source, scoped to the existing length-property lowering.
    pub array_record_length_local: Option<u32>,
    pub array_stack_records: std::collections::HashMap<u32, crate::array_record_stack::Record>,
    /// The for-of loop being lowered, if it may walk a `Map` or a `Set`.
    pub(crate) collection_loop: Option<crate::collection_record::CollectionLoop>,
    pub pending_declares: Vec<(String, crate::types::LlvmType, Vec<crate::types::LlvmType>)>,

    /// LocalIds that are provably integer-valued — i.e., initialized from
    /// an integer literal and never the target of a `LocalSet` (only the
    /// `Update` expression and reads are allowed). Populated once per
    /// function by `crate::collectors::collect_integer_locals` at each
    /// `compile_*` entry point.
    ///
    /// Used by `BinaryOp::Mod` lowering to emit integer modulo via
    /// `fptosi → srem → sitofp` instead of `frem double`. `frem` lowers to
    /// a libm `fmod()` call on ARM (no hardware instruction), costing
    /// ~15ns per iteration — integer modulo is a single `msub` after
    /// LLVM's SCEV hoists the conversions. Turned factorial
    /// (`sum += i % 1000` in a 100M loop) from 1550ms → ~150ms on ARM.
    pub integer_locals: &'a std::collections::HashSet<u32>,

    /// LocalIds that are integer-valued within **i64** range but not provably
    /// within i32 range, mapped to a conservative `log2(|value|)` bound.
    ///
    /// `integer_locals` above is an i32-RANGE set — it gates i32 shadow slots,
    /// so it must stay narrow. The `%` fast path converts with
    /// `fptosi double -> i64` and only needs i64-range integrality, so it
    /// additionally consults this map. Sole consumer:
    /// `type_analysis::numeric::integer_magnitude_bits`. Populated per function
    /// by `collectors::int_valued_i64_locals::collect_int_valued_i64_locals`.
    pub int_valued_i64_locals: &'a std::collections::HashMap<u32, u32>,

    /// LocalIds whose writes are all explicit `>>> 0` u32 casts. These locals
    /// can use the same i32 bit-pattern slot as signed integer locals for
    /// bitwise consumers, but ordinary JS reads must convert with `uitofp` so
    /// values above INT32_MAX remain observable as unsigned numbers.
    pub unsigned_i32_locals: &'a std::collections::HashSet<u32>,

    /// LocalIds whose runtime value provably can never be a BigInt: every
    /// assignment to the local is a non-BigInt expression (an `Int32Array`
    /// element, a bitwise result, a comparison, …). Computed once per region by
    /// `collect_not_bigint_locals`. Consumed by `is_provably_not_bigint` to
    /// authorize the inline non-BigInt bitwise fast path for `Any`-typed
    /// accumulators (bcryptjs's Feistel `l`/`r`) that `is_numeric_expr` can't
    /// prove numeric. Never treat this as "finite" — an out-of-bounds
    /// typed-array read is `undefined`/NaN (still non-BigInt), so the bitwise
    /// lowering keeps the NaN-safe guarded `toint32_wrap` for these.
    pub not_bigint_locals: &'a std::collections::HashSet<u32>,

    /// #8105: LocalIds proven to hold a JS **Number by construction** — every
    /// write into the local is an expression the spec guarantees evaluates to
    /// a Number. Unlike [`FnCtx::stable_local_type_proof`], this survives
    /// reassignment, which is the whole point: `let x = 0.0; … x = x * x - …`
    /// had no numeric proof at all, so every `x * x` bailed to the
    /// BigInt-aware `js_dynamic_mul`.
    ///
    /// A JS Number's Perry representation IS its raw double (numbers carry no
    /// NaN-box tag), so membership licenses both halves of the numeric fast
    /// path: skipping the dynamic helper AND skipping the residual
    /// `js_number_coerce`. Structural, never a declared type — see
    /// `collectors::collect_number_by_construction_locals`.
    pub number_by_construction_locals: &'a std::collections::HashSet<u32>,
    /// `let` bindings the whole-program facts prove hold only Numbers
    /// (`codegen/facts_number_locals.rs`). A read is a Number; unlike
    /// `number_by_construction_locals` this says nothing about the operands
    /// of the writes, which keep their own lowering.
    pub facts_number_locals: &'a std::collections::HashSet<u32>,
    /// Boxed or captured bindings the whole-program facts prove hold only
    /// Numbers (R-NUM-CELL, `codegen/facts_number_locals.rs`). They keep
    /// their cell; a read is the raw double, an update is inline and a store
    /// has no write barrier. Never in `facts_number_locals`, which also
    /// promises a plain frame slot without a root.
    pub facts_number_cells: &'a std::collections::HashSet<u32>,
    /// Locals the whole-program interval proof shows hold only int32 values
    /// (`codegen/facts_int32_locals.rs`).
    pub facts_int32_locals: &'a std::collections::HashSet<u32>,

    /// Gen-GC Phase A sub-phase 3a: pointer-typed local → shadow-
    /// frame slot index. Empty on native statepoint targets.
    /// Sub-phase 3b uses this map at `Stmt::Let` / `LocalSet`
    /// lowering sites to emit `js_shadow_slot_set(idx, bits)` so
    /// the frame reflects the live pointer state at the following
    /// safepoint. Today — just tracked, not consumed.
    pub shadow_slot_map: std::collections::HashMap<u32, u32>,
    /// Shadow slots bound once in the function-entry setup and deliberately
    /// kept active until return. This is used for immutable loop aliases read
    /// from an already-rooted array: the local alloca is stable, and retaining
    /// its current value for the function lifetime avoids per-iteration TLS
    /// bind/clear traffic without weakening GC reachability.
    pub persistent_shadow_slots: std::collections::HashSet<u32>,
    /// Top-level statement index → shadow-frame slot indices that can be
    /// cleared after lowering that statement. Built once per user function
    /// from HIR local-reference last-use information.
    pub shadow_slot_clears_after_stmt: std::collections::HashMap<usize, Vec<u32>>,
    /// Slot indices that have had at least one `js_shadow_slot_bind` (or
    /// value-set) emitted so far. Slots start zeroed and are only ever
    /// written through the bind/set helpers, so a scheduled CLEAR of a
    /// never-bound slot is a provable no-op (`js_shadow_slot_set(idx, 0)` on
    /// a slot that already holds 0) — `emit_shadow_slot_clear` skips it.
    /// Seeded at construction with the entry-bound parameter slots.
    pub shadow_slots_bound: std::collections::HashSet<u32>,

    /// #7469: pooled frame-rooted allocas for expression temporaries — see
    /// [`crate::rooting::TempRootPool`]. Starts empty; grows on the first
    /// protected temporary this function lowers.
    pub temp_roots: crate::rooting::TempRootPool,
    /// Compiler-only lexical bindings to pooled frame roots.
    pub scoped_temp_roots: Vec<(perry_hir::types::LocalId, String)>,

    /// #7773/#7506: LocalIds whose `Number`/`Int32` value came from an
    /// initializer whose numeric answer is only a declared type — `const v =
    /// o.x` on an `x: number` field, or `const sum = o.x + o.y`. This includes
    /// both `Any` locals refined by codegen and locals the HIR already typed as
    /// numeric.
    ///
    /// The `Any` refinement remains load-bearing (without it every ordinary
    /// field read loses the numeric fast path), but both it and an HIR numeric
    /// type can copy a declared field type rather than prove a runtime value.
    /// The local then reads as `is_numeric_expr`, which licenses a bare `fadd`
    /// / `fmul` on whatever the slot holds — and arithmetic on a NaN-boxed
    /// value PRESERVES ITS PAYLOAD, so a string laundered in through `as any`
    /// came back out of a multiply still tagged as a string.
    ///
    /// Consumed by `type_analysis::numeric_proof_is_declared_only`, which turns
    /// the trust into a four-instruction runtime tag test instead.
    pub declared_only_numeric_locals: std::collections::HashSet<u32>,

    /// Cached pointer to this function's `InlineArenaState` slot. Ordinary
    /// functions populate it with the runtime accessor; arena-threaded
    /// recursive bodies seed it from their hidden pointer parameter.
    ///
    /// `None` until the first `new` lowers; thereafter `Some(slot_name)`
    /// (e.g. `"%r3"`).
    pub arena_state_slot: Option<String>,
    /// `arena_state_slot` is a lazily-resolved null-initialized slot minted by
    /// `load_inline_arena_state` (as opposed to a seeded hidden parameter).
    pub arena_state_lazy: bool,
    /// This activation's agent-pointer block address on Apple aarch64, read
    /// once at the body's start (`agent_ptr::begin_activation`); `None`
    /// where the body has no such start, and every site reads it itself.
    pub agent_block: Option<agent_ptr::ActivationBlock>,

    /// Per-class cached `keys_array` global slots. The
    /// `@perry_class_keys_<class>` global is set once at module init,
    /// then read on every `new ClassName()`. LLVM's LICM doesn't hoist
    /// the load out of the loop because the inline-alloc slow path
    /// calls into the runtime and LLVM can't prove the call doesn't
    /// modify the global. We hoist it manually here: the first `new`
    /// site for each class allocates a stack slot, emits a load+store
    /// at function entry (via `entry_init_load_global`), and
    /// subsequent sites for the same class load from the slot.
    pub class_keys_slots: std::collections::HashMap<String, String>,

    /// Per-class cached ShapeId global slots, paired one-for-one with
    /// [`Self::class_keys_slots`]. Shape ids are scalar metadata rather than GC
    /// pointers, so these entry-hoisted copies need no shadow-slot binding.
    pub class_shape_slots: std::collections::HashMap<String, String>,
    /// #8122: per-class `<2 x i64>` object-header prefix image, keyed by class
    /// name + the packed GcHeader word it was built with. Read by the inline
    /// `new` path so every allocation stores the prefix with ONE vector store
    /// instead of rematerialising the packed constant per site. Either an
    /// entry-hoisted stack slot holding the module-level image global (loaded
    /// per site — a value loaded at one site does not dominate another) or,
    /// as the fallback, an SSA value composed in the entry region.
    pub class_header_images: std::collections::HashMap<(String, u64), HeaderImageSource>,

    /// Immutable locals initialized from an exact `receiver.length` read,
    /// keyed by the snapshot local. The read itself retains ordinary property
    /// semantics; a later counted-loop guard may use the association only
    /// after proving the receiver is a packed Array/Array-subclass.
    pub array_length_snapshots: std::collections::HashMap<u32, u32>,

    /// Scoped facts established by the string-array masked-window loop
    /// versioner. The entry guard proves every slot in the window is an
    /// in-bounds SSO-or-heap string, so reads may bypass ordinary array
    /// dispatch and string `.length` needs no dynamic miss arm.
    pub string_window_array_facts: Vec<StringWindowArrayFact>,

    /// #6794 follow-up (b): shadow slots that a masked-window region fast copy
    /// has already cleared to 0 for a currently-suppressed local. Because
    /// `emit_shadow_slot_update_for_expr` skips every write to a local in the
    /// copy's Number-local scope (`type_analysis::local_is_number`), such a
    /// slot provably stays 0 for the rest
    /// of the suppression window — so every later per-statement clear of it (the
    /// `_tlv_get_addr`-heavy `js_shadow_slot_set(slot, 0)` that dominated
    /// bcryptjs `_encipher` profiles) is a redundant no-op. `emit_shadow_slot_clear`
    /// skips slots in this set; entries are added right after the first clear and
    /// removed the moment the local leaves that scope.
    pub suppressed_cleared_shadow_slots: std::collections::HashSet<u32>,

    /// Step 4b (#10884): loop / body regions whose body is not lowered yet
    /// (`stmt::region_loop`), and the facts active while an F-body lowers.
    pub region_loops: Vec<crate::stmt::region_loop::Pending>,
    pub region_loop_facts: Vec<crate::stmt::region_loop::Active>,

    /// repsel #7480 / #5093: scoped loop-versioning facts for element-shape
    /// loops (`for (…) sum += arr[i].field`). Pushed only around the FAST
    /// clone of `lower_element_shape_versioned_for`
    /// (`stmt/element_shape_loop.rs`). Inside that clone `arr[i].field`
    /// lowers to a bare element load plus a small residual per-element check
    /// with a single side exit — no element-read tier, no guard call, no
    /// per-access volatile gate load.
    pub element_shape_loop_facts: Vec<ElementShapeLoopFact>,

    /// Parallel i32 counter slots for integer loop counters that are
    /// used as bounded array indices. When a for-loop counter is in
    /// `integer_locals` AND has a bounded-index descriptor, `lower_for`
    /// allocates a parallel i32 alloca tracked here. The `Expr::Update`
    /// lowering increments the i32 slot alongside the normal double slot,
    /// and the IndexGet/IndexSet bounded fast-path loads the i32 directly
    /// instead of emitting a `fptosi double → i32` on every iteration.
    ///
    /// Eliminates ~3 cycles per iteration on M-series (fcvtzs latency)
    /// on hot array-walking loops like `for (let i = 0; i < arr.length;
    /// i++) arr[i] = expr`.
    pub i32_counter_slots: std::collections::HashMap<u32, String>,
    /// Array-record source local -> i1 slot holding the packed-f64 loop
    /// admission its counted entry computed beside the shape proof. Written
    /// at that entry, consumed by the versioned loop that reads the source.
    pub record_packed_admissions: std::collections::HashMap<u32, String>,
    /// Unboxed reduce-accumulator redirect, active only while a packed fast
    /// clone is being lowered: local id -> plain (addrspace-0) F64 alloca.
    /// The clone's preheader tag-tested the local as a Number and moved its
    /// value here; every in-clone read/write of the local goes through this
    /// alloca (mem2reg promotes it to a register — the GC-root slot's
    /// store-to-load-forward chain was the reduce rows' latency floor), and
    /// every clone exit (fall-through and side-exit trampoline) writes the
    /// value back to the real slot. A genuine double's bits ARE its nanbox,
    /// so no conversion exists on either edge; the stale number left in the
    /// root slot during the clone is harmless to a GC scan.
    pub numeric_accumulator_f64_slots: std::collections::HashMap<u32, String>,
    /// #9254 active materialised receiver descriptors. Entries carry
    /// poll-refreshed receiver addresses, cached scalar lengths and bounds,
    /// scoped packed/masked representation proofs, or non-moving native
    /// buffer views. Lookup, nested-scope teardown and boundary validation
    /// live in that table instead of independent `FnCtx` maps.
    pub receiver_descriptors: crate::collectors::ReceiverDescriptorTable,
    /// N2: the planned function-level element bases of the method body
    /// (`stmt::fn_base`).
    pub fn_base: crate::stmt::fn_base::Pending,
    /// The loops that hold an Array local's length by the facts
    /// (`expr::held_len`), innermost last.
    pub held_lens: Vec<held_len::HeldLen>,
    /// The loops being lowered and the polls each may take back
    /// (`stmt::loops::bounded_poll`).
    pub loop_polls: crate::stmt::bounded_poll::Scopes,
    /// When set, `emit_armed_gc_loop_safepoint` gates its VOLATILE armed
    /// load on `(counter & 63) == 0`, so the poll's serialization cost (and
    /// the receiver-cache re-derive it forces on every element) is paid once
    /// per 64 iterations instead of per iteration. Sound because the clone
    /// body is call-free — the poll is its only collection point, and a
    /// 64-iteration drain delay on a sub-nanosecond loop body is far inside
    /// the poll contract's tolerance. Holds the counter's i32 slot; set and
    /// cleared by the packed fast-clone lowering.
    pub poll_stride_counter_slot: Option<String>,
    /// R-POLL-AT-CALL: where a fired latch poll branches (set around the latch poll).
    pub poll_reenter: Option<String>,
    /// Depth of R-LOOP-NOPOLL-CLONE fast copies being lowered
    /// (`stmt/loops/nopoll_clone.rs`): no loop poll inside one; its emitted
    /// call blocks are cut afterwards.
    pub nopoll_clone_depth: u32,
    /// Depth of loop copies being lowered whose emitted blocks
    /// `clone_body::enter_only_if_leaf` checks afterwards: a copy that keeps
    /// a collecting call is never entered.
    pub leaf_checked_copy_depth: u32,
    /// Typed receivers a nopoll fast copy loaded once at its entry
    /// (`nopoll_clone::hoist_typed`): binding id -> length and data address.
    /// Set only while that copy is lowered.
    pub nopoll_typed: std::collections::HashMap<u32, crate::expr::typed_element::HoistedOwner>,
    /// R-TA-INT-CMP-BRANCH: the `if` test being lowered (by address) and its
    /// then/else labels. When that very expression lowers as an integer
    /// element compare, both of its arms branch to the labels and the block
    /// is left terminated (`stmt/if_stmt.rs`). Taken by the first compare
    /// that sees it.
    pub branch_test: Option<(usize, String, String)>,
    /// R-LOOP-NOPOLL-STRIDE: while a `while` loop's call-free copy is
    /// lowered, its stride counter slot, the generic copy's label, and the
    /// blocks that count it down (`safepoint::emit_stride_test`).
    pub nopoll_stride: Option<(String, String, Vec<usize>)>,
    /// R-NOPOLL-PRIVATE: while a loop's call-free copy is lowered, where it
    /// leaves to and the inner clones that hold locals in private storage.
    pub nopoll_private: Option<crate::stmt::NopollPrivate>,
    /// R-NOPOLL-RESUME: while a split loop's generic copy is lowered, the
    /// address of that loop's init. A cut from the call-free copy enters the
    /// generic copy mid-loop, where the init's literal is not the counter.
    pub nopoll_resumed_init: Option<usize>,
    /// R-TA-HOLD: binding -> (kind, length slot, base slot).
    pub ta_held: std::collections::HashMap<u32, (u8, crate::block::TaHold)>,
    /// R-TA-RESOLVE-ONCE: the bindings whose element base is known.
    pub ta_resolves: crate::expr::ta_resolve::Resolves,
    /// R-TA-HOLD: the live regions lowered so far (`ta_hold::prove_regions`).
    pub ta_hold_regions: Vec<crate::expr::ta_hold::Region>,
    /// Set while R-TA-INT-CMP lowers a compare through its generic (slow)
    /// path, so that lowering does not take the rule again and recurse.
    pub ta_int_cmp_off: bool,
    /// Array bindings a nopoll fast copy found live (not forwarded) at its
    /// entry, after healing them there (`heal_holder::heal_at_entry`): the
    /// copy's reads of them skip the forwarded test. Set only while that
    /// copy is lowered.
    pub nopoll_live: std::collections::HashSet<u32>,
    /// R-NOPOLL-IC: the learned region words (word, tries globals) the
    /// generic copies of the enclosing nopoll splits created, by what the
    /// word encodes (keys, stored/boxed/R masks). A fast copy primes no word
    /// (the prime is a call, cut to the generic copy), so its guards share
    /// the generic copy's: one word per (keys, masks) means the same thing
    /// at every site, and each guard still tests the object's shape id.
    pub nopoll_region_sites:
        std::collections::HashMap<(Vec<String>, u32, u32, u32), (String, String)>,
    /// Loops lowered so far inside a call-free clone TIER (element-shape,
    /// stable-packed, packed-f64, callback-deopt indexed): their poll was
    /// elided by the tier, not by a nopoll fast copy. A loop whose generic
    /// lowering took such a tier gets no second fast copy.
    pub call_free_tier_loops: u32,
    /// Update-only INTEGER accumulators (`c++` count loops) inside a packed
    /// fast clone: while a local id is in this set, `Expr::Update` touches
    /// ONLY its parallel i32 slot (a promotable alloca — the loop-carried
    /// value becomes a 1-cycle integer add instead of the double slot's
    /// load→fadd→store chain, which cost the count loops ~5 cycles/element
    /// of pure latency). The double slot goes stale for the clone's duration
    /// and is re-synced (`sitofp` + store) at every clone exit. Admission
    /// (packed preheader): writes are Update-only, the local is an
    /// integer-local with an i32 slot, and an entry range test proves
    /// |value| < 2^30 so `bound <= 16M` iterations cannot wrap the i32.
    pub deferred_integer_update_accumulators: std::collections::HashSet<u32>,

    /// Representation-selection Phase 1 (`internals/representation.md`):
    /// LocalId → selected slot representation. Absent = `Boxed` (double slot in
    /// `ctx.locals`). An `I32`/`U32` entry means the i32 alloca registered in
    /// `ctx.i32_counter_slots` is the CANONICAL AND ONLY storage for the
    /// local: there is no double slot, no dual writes, and no shadow-stack GC
    /// binding — a boxed double is materialized (`sitofp`/`uitofp`) only at
    /// genuinely-boxed use sites. See `expr/slot_rep.rs` for the mechanism,
    /// eligibility, and the range-soundness audit.
    pub local_slot_reps: std::collections::HashMap<u32, SlotRep>,
    /// INT64D: LocalId -> the `i64` alloca of a local the facts give `I64`
    /// (`int64_local`), its only storage. Its `local_slot_reps` entry is
    /// `SlotRep::I64`; it is never in `i32_counter_slots` or `locals` (a
    /// bound parameter keeps its unwritten entry slot in `locals`).
    pub i64_local_slots: std::collections::HashMap<u32, int64_local::IntSlot>,
    /// R-U8-ARITH lane locals (`u8_arith::lower_let`): a `const` whose
    /// initializer is a lane value, held as the pair beside its own slot.
    pub u8_lane_locals: std::collections::HashMap<u32, crate::expr::u8_arith::LaneLocal>,
    /// R-INT-OR-MISS (`int_or_miss`): the body's walk and its pair locals.
    pub iom: crate::expr::int_or_miss::State,
    /// The `const` the statement being lowered declares, when every later
    /// read of it stands in a lane (`u8_arith::lane_only_let`).
    pub u8_lane_let: Option<u32>,
    /// R-U8-ARITH miss arm (`u8_arith::MissArm`): set while the value tree
    /// of a one-statement lane store is lowered; a lane read then ends its
    /// cold arm by finishing the statement instead of merging a miss flag.
    pub u8_miss_arm: Option<crate::expr::u8_arith::MissArm>,
    /// R-U32-LANE (`exact_local::lower_let`): a `const` whose value is an
    /// exact integer, held as an `i64` beside its own slot.
    pub exact_lane_locals: std::collections::HashMap<u32, crate::expr::exact_local::ExactLocal>,

    /// Whether this function context permits canonical-i32 storage selection.
    /// False for async / generator / `was_plain_async` bodies — the async-to-
    /// generator transform boxes body locals into shared cells, which the
    /// canonical model must not touch. Checked at the `Stmt::Let` eligibility
    /// site together with the `PERRY_CANONICAL_I32_LOCALS` env gate.
    ///
    /// #7109: module-init / program-entry bodies are no longer excluded. They
    /// are ordinary straight-line synchronous bodies lowered by the same
    /// `stmt::lower_stmts_inner` as a function body, so the same per-value
    /// rules decide. See [`crate::expr::MODULE_INIT_CONTEXT`] for the audit and
    /// for what stays excluded there.
    pub repsel_context_allows_canonical_i32: bool,

    /// Whether this context permits codegen to ACT on a `Ptr<Shape>` receiver
    /// proof ([`FnCtx::ptr_shape_receiver_fact`]).
    ///
    /// Independent of `repsel_context_allows_canonical_i32`: its own gate
    /// (`collectors::ptr_shape_locals_enabled`), which alone decides in an entry body; an
    /// ordinary body must also pass the structural rule (`RepselContextFlags::derive`).
    pub repsel_context_allows_ptr_shape: bool,

    /// Why this context forbids codegen from acting on a `Ptr<Shape>` receiver
    /// proof, for the `--opt-report` unconsumed-promotion record; `None` when it
    /// permits it. Same split as `repsel_context_allows_ptr_shape`: `repsel_context_denial` names
    /// no rule in entry bodies, because canonical selection is allowed there.
    pub repsel_ptr_shape_context_denial: Option<&'static str>,

    /// Why this context forbids canonical (i32/u32/Str) selection, for
    /// `--opt-report` (#6952) and the promotion census (#7106); `None` when it
    /// permits it.
    ///
    /// The two `repsel_context_allows_*` flags are taken *before* any per-value
    /// rule runs, so a suppressed context recorded nothing at all — neither a
    /// selection nor a denial. In the report that is indistinguishable from "the
    /// program has no candidate values", which is exactly the ambiguity the
    /// census exists to remove, one stage upstream. Carrying the reason lets the
    /// `Stmt::Let` site record a denial for every local that WOULD have been
    /// eligible, so "module init is excluded" is a named rule with a count
    /// instead of a silent zero.
    ///
    /// Deliberately `None` when the only thing that is off is the
    /// `PERRY_CANONICAL_{I32,STR}_LOCALS` env gate: that is a bisection knob,
    /// and its arms must not grow report entries the default build lacks.
    pub repsel_context_denial: Option<&'static str>,

    /// Representation-selection Phase 5a (`collectors/proven_this.rs`): when
    /// this body is a proven-`this` method clone, the `Ptr<Shape>` proof
    /// carried by `this`. Consumed by [`FnCtx::ptr_shape_receiver_fact`], which
    /// is what makes every `this.field` in the clone lower to the bare
    /// fixed-offset form instead of the per-access guard diamond.
    ///
    /// `None` in every ordinary body — including the PUBLIC method body, which
    /// keeps today's guarded lowering because its receiver is unproven.
    pub proven_this: Option<crate::collectors::PtrShapeLocal>,

    /// #10906: a metadata-only class candidate for `this` in a closed-shape
    /// object-literal method body — the `__AnonShape_*` class its literal
    /// allocates. Nominates only the guarded class-field get/set paths, whose
    /// runtime class-id/shape check owns the fallback; `receiver_class_name`
    /// never sees it, so nothing that trusts a proven receiver does either.
    pub guarded_this_class: Option<String>,

    /// #8774: parameter-local exact-shape proofs installed only in a guarded
    /// `$pshape_args` method clone.  Like `proven_this`, each value remains a
    /// tagged JSValue in its ordinary shadow-bound slot; field lowering reloads
    /// that slot before deriving a raw pointer.
    pub proven_shape_params: std::collections::HashMap<u32, crate::collectors::PtrShapeLocal>,

    /// Phase 5a: `(class, method)` pairs with an emitted proven-`this` clone.
    /// The two proven call sites consult this before routing; a hit also
    /// proves the receiver's exact class DECLARES the method (own
    /// declarations only), which is what rules out a subclass `this`.
    pub pshape_methods:
        &'a std::collections::HashMap<(String, String), crate::collectors::PtrShapeLocal>,
    /// #8774: module-local guarded exact-shape parameter clone plans.
    pub pshape_arg_methods:
        &'a std::collections::HashMap<(String, String), crate::collectors::ProvenShapeArgPlan>,

    /// Module-local methods whose nonnegative-index clone was actually
    /// emitted. Call lowering gates on this registry rather than re-running
    /// eligibility over `classes`, which also contains imported structural
    /// stubs.
    pub nonnegative_index_methods: &'a std::collections::HashMap<(String, String), Vec<u32>>,

    /// Raw live array handles supplied only to a fallback-free indexed-method
    /// clone. The caller's versioned-loop admission proves the complete index
    /// range and revalidates every handle before entering each fast iteration.
    /// Public and ordinary `$idx_u31` bodies always leave this map empty.
    pub trusted_array_param_handles: std::collections::HashMap<u32, String>,

    /// Active fallback-free loop versions. The newest fact belongs to the
    /// innermost fast loop. Its scalar fingerprints are revalidated at each
    /// iteration entry before these live array handles may be consumed.
    pub versioned_indexed_loop_facts: Vec<VersionedIndexedLoopFact>,

    /// Scoped direct Array/Array-subclass iteration facts. The preheader
    /// descriptor contains scalar layout data only; `live_receiver_handle`
    /// is refreshed by the iteration-entry check before direct loads.
    pub stable_packed_loop_facts: Vec<StablePackedLoopFact>,

    /// #7142: the subset of [`Self::pshape_methods`] the class-id dispatch
    /// tower may route to. A profitability filter only — see
    /// `collectors::pshape_tower_route_profitable`. Soundness at that site comes
    /// entirely from the emitted inline keys check, never from this set.
    pub pshape_tower_routable: &'a std::collections::HashSet<(String, String)>,

    /// Locals referenced anywhere inside a nested closure body (including
    /// explicit capture lists). Excluded from canonical-i32 selection — the
    /// capture machinery stays on the boxed protocol. Empty when
    /// `repsel_context_allows_canonical_i32` is false.
    pub repsel_closure_ref_locals: std::collections::HashSet<u32>,

    /// Representation-selection Phase 3a: whether this function context
    /// permits canonical-Str selection. Mirrors
    /// `repsel_context_allows_canonical_i32` (sync bodies only; #7109 lifted
    /// the module-init exclusion from both together) but gated on
    /// `PERRY_CANONICAL_STR_LOCALS` instead, so the two phases can be
    /// A/B-tested independently.
    pub repsel_context_allows_canonical_str: bool,

    /// Phase 3a eligibility pre-pass result
    /// (`collect_canonical_str_ineligible_locals`): locals with a
    /// non-string-proven reassignment, an equality compare against a
    /// non-proven-string operand (the `other_side_is_any` hazard), or a
    /// catch binding. Never selected canonical-Str. Empty when
    /// `repsel_context_allows_canonical_str` is false.
    pub repsel_str_ineligible_locals: std::collections::HashSet<u32>,

    /// Representation-selection Phase 2 (`codegen/spec_abi.rs`): FuncId →
    /// specialization plan for functions that have an emitted specialized
    /// entry in this module. Direct `FuncRef` call sites consult this to
    /// dispatch statically-proven sites to the raw-ABI symbol.
    pub spec_abi_functions: &'a std::collections::HashMap<u32, crate::codegen::SpecFnPlan>,

    /// Constructively verified return facts for specialized module functions.
    /// Consumed only when the current call's arguments prove the same plan.
    pub spec_return_proofs: &'a std::collections::HashMap<u32, HirType>,

    /// Phase 2 pre-pass output (`collectors/spec_abi_sites.rs`): LocalIds
    /// proven to permanently hold one specific non-view typed array. A call
    /// arg `LocalGet(id)` matches a `TaPtr` slot only when `id` is here AND in
    /// `spec_ta_ready` (its binding statement already lowered at top level).
    pub spec_ta_bindings: &'a std::collections::HashMap<u32, crate::collectors::SpecTaBinding>,

    /// Dominance mirror for `spec_ta_bindings`: ids whose top-level binding
    /// `Stmt::Let` has been lowered in THIS body (inserted by
    /// `stmt::lower_top_level_stmts`). A proven binding is only usable at call
    /// sites it dominates; closure bodies get their own (empty) set.
    pub spec_ta_ready: std::collections::HashSet<u32>,

    /// Parameters of THIS body that the specialized entry binds as a raw
    /// LLVM `i32` (`SpecParamRep::I32`). Their JS value is an exact integer
    /// inside the signed 32-bit range by calling convention — never
    /// fractional, never `-0`, never NaN — which is the leaf fact
    /// `lower_call/func_ref.rs` composes into a raw-`i32` argument proof for
    /// a (typically self-recursive) call back into the same entry. Empty in
    /// the generic body, in module init, and in every closure.
    pub spec_i32_params: std::collections::HashSet<u32>,
    /// Parameters of THIS specialized body whose public entry admitted only the
    /// two boolean tags (a Boolean descriptor guard). While such a parameter
    /// is never written, its truthiness is tag identity. Empty in the generic
    /// body, in module init, in methods and in every closure.
    pub spec_bool_params: std::collections::HashSet<u32>,
    /// P2: the signature's `ret` when this body is a typed entry (`F$sig`):
    /// an I32 `return` hands back the raw i32, and check
    /// mode witnesses every returned value against it (§5).
    pub sig_return: Option<crate::codegen::FactsRep>,
    /// Check mode: the typed entry's I32 result is tolerated
    /// (`FactsSignature::ret_zero_tol`): its witness admits `-0`.
    pub sig_return_zero_tol: bool,
    /// VR-3b: the value record this typed entry returns as its
    /// lanes (`codegen::record_sig::lower_return`).
    pub sig_record_return: Option<crate::codegen::FactsRecRep>,
    /// P2: the module's typed methods (`CrossModuleCtx::typed_methods`).
    pub typed_methods:
        &'a std::collections::HashMap<u32, crate::codegen::signature_entry::TypedMethod>,
    /// Bindings initialized from a declared typed-array element read
    /// (`typed_element::yields_element`). A selection hint for the relational
    /// lowering, which is exact for any value.
    pub typed_element_locals: std::collections::HashSet<u32>,
    /// The body's `Object.create(P)` binding families
    /// (`layout_desc::create_families`).
    pub create_families: crate::layout_desc::create_families::CreateState,
    /// MAPMIXED: the method site emitted next carries `SITE_DIRECT_MAP_ARM`
    /// (its heap receivers of a non-ordinary cell kind are realm-born Maps
    /// whose member is the intrinsic one). Set by the generic dispatch around
    /// the emission only; the site takes it.
    pub map_kind_arm: bool,
    /// The open class-guard run (`class_guard_memo`).
    pub class_guard_window: Option<class_guard_memo::Window>,
    /// The open Map get-then-set regions (`map_entry_fusion`).
    pub map_entry_fusion: map_entry_fusion::State,

    /// Parallel `i1` slots for ordinary boolean locals that have stayed inside
    /// the representation-first subset. The generic `double` slot remains as a
    /// compatibility shadow for existing lowering paths, but typed consumers
    /// load this slot directly and materialize TAG_TRUE/TAG_FALSE only at a
    /// JSValue boundary. Unsupported writes remove the entry.
    pub i1_local_slots: std::collections::HashMap<u32, String>,

    /// LocalIds that appear anywhere inside an `index` subexpression of an
    /// array/buffer/typed-array access (`arr[i]`, `buf[k+1]`, `uint8[j]`,
    /// `arr.at(n)`, etc.). Populated once per function by
    /// `crate::collectors::collect_index_used_locals` at each `compile_*`
    /// entry point.
    ///
    /// Used as a gate on the Let-site i32 shadow allocation (issue #140):
    /// without this guard, every mutable integer-valued local got a parallel
    /// i32 slot — fine for real loop counters (`for (let i=0; i<arr.length;
    /// i++) arr[i] = v`, where the i32 load skips a `fptosi` per iteration)
    /// but harmful for pure accumulators (`sum = sum + 1`), where the shadow
    /// turns a clean `load/fadd/store` body into a dual `load/add/store +
    /// dead sitofp+store` body that LLVM's autovectorizer refuses to fold
    /// into a SIMD reduction, especially with the `asm sideeffect`
    /// loop-preservation barrier from issue #74 in place.
    pub index_used_locals: &'a std::collections::HashSet<u32>,

    /// (Issue #436) Locals where every write (Stmt::Let init, LocalSet,
    /// Update) has a strictly-i32-bounded rhs per
    /// `is_strictly_i32_bounded_expr`. Excludes the dangerous
    /// Add/Sub/Mul-of-int-stable arm (the #435 accumulator-overflow
    /// shape) but includes pure bitwise ops (`a & b`, `a ^ b`, `a >> n`),
    /// the explicit i32 coerces (`expr | 0`, `expr >>> 0`), Buffer-byte
    /// loads, MathImul, Update (i++/i--), and calls to clamp /
    /// returns_integer functions.
    ///
    /// Used at the Let-site `needs_i32_slot` gate alongside
    /// `index_used_locals`: a local qualifies for the i32 fast path if
    /// it's transitively-index-used OR strictly-i32-bounded. Image_conv's
    /// FNV-1a `h` accumulator is the latter case — its writes are
    /// `(h ^ dst[i]) | 0` (explicit coerce) and `imul32(h, K)`
    /// (returns_integer call), both strict, so `h` stays on i32 even
    /// though it's never used as an array index.
    pub strictly_i32_bounded_locals: &'a std::collections::HashSet<u32>,

    /// Compile-time i18n resolution context. When `Some`, the
    /// `Expr::I18nString` lowering looks up the translation for the
    /// default locale at compile time and emits the resolved string
    /// (with runtime interpolation for `{name}` placeholders). When
    /// `None`, the lowering falls back to the verbatim key string.
    ///
    /// The data is owned by `compile_module` (built once from
    /// `opts.i18n_table`) and threaded through every `FnCtx`
    /// instantiation as a shared borrow.
    pub i18n: &'a Option<I18nLowerCtx>,

    /// Issue #100: per-site target prefix for `Expr::DynamicImport`.
    /// Maps the path-string from `DynamicImport::paths` to the
    /// sanitized module prefix whose `@__perry_ns_<prefix>` global the
    /// dispatcher must load. Empty if this module performs no dynamic
    /// imports — the empty-map branch keeps codegen safe against a
    /// stray `DynamicImport` node leaking past the resolver.
    pub dynamic_import_path_to_prefix: &'a std::collections::HashMap<String, String>,

    /// Local-variable class aliases: `let_name → class_name` for any
    /// `Stmt::Let { name, init: Some(Expr::ClassRef(class_name)) }`
    /// in the current function. Also propagated through `LocalGet`
    /// chains (`const A = SomeClass; const B = A; new B()`) by
    /// looking up the source local's name via `local_id_to_name`.
    /// Populated by the Stmt::Let lowering in
    /// `crates/perry-codegen/src/stmt.rs` and consulted by `lower_new`
    /// when an `Expr::New { class_name }` lookup in `ctx.classes`
    /// misses — `let C = SomeClass; new C()` then reroutes through
    /// `lower_new("SomeClass", args)` instead of falling back to the
    /// empty-object placeholder.
    ///
    /// Owned per-function: each `compile_function`/`compile_method`/
    /// `compile_closure`/etc. instantiation gets a fresh empty map.
    /// Aliases don't escape function boundaries because the let
    /// binding's scope ends with the function.
    pub local_class_aliases: std::collections::HashMap<String, String>,

    /// Refs #740: when an object literal embeds a class reference in a
    /// field (`const O = { Inner: class extends Base {…} }`), record
    /// `local_id_of_O → { "Inner" → "__anon_class_N" }` so subsequent
    /// `new O.Inner(args)` and `let C = O.Inner; new C(args)` reads can
    /// resolve back to the underlying class. Without this, both fall
    /// through to the empty-object placeholder.
    pub local_class_field_aliases:
        std::collections::HashMap<u32, std::collections::HashMap<String, String>>,

    /// `LocalId → name` lookup table for chained class alias
    /// resolution. The HIR's `Stmt::Let { name, .. }` gives us the
    /// (id, name) pair at lowering time, but the rest of FnCtx tracks
    /// locals by id only (e.g. `ctx.locals: HashMap<u32, String>` is
    /// id → SSA slot, `ctx.local_types` is id → HIR type). To handle
    /// `let B = A; new B()` where `A` is itself a class alias, we
    /// need to look up the *name* of the LocalGet's id so we can
    /// check `ctx.local_class_aliases` (which is keyed by name).
    /// Populated by Stmt::Let alongside `ctx.local_class_aliases`.
    pub local_id_to_name: std::collections::HashMap<u32, String>,

    /// Local value aliases created by `let alias = local` or `alias = local`.
    /// The value is the canonical source local at the time of the write. Loop
    /// cached-length and bounded-index proofs use this to conservatively reject
    /// `arr.length` proofs when `arr` has another local name that can mutate the
    /// same array through `alias.push()`, `alias.length = ...`, or generic
    /// receiver calls.
    pub local_value_aliases: std::collections::HashMap<u32, u32>,

    /// Immutable local aliases of producer-proven imported object literals.
    /// The value is the original consumer import binding used to look up the
    /// cross-module capability.
    pub local_imported_object_aliases: std::collections::HashMap<u32, String>,

    /// Names of imports that are exported variables (not functions).
    /// When an ExternFuncRef with one of these names appears as a value,
    /// the codegen calls the getter instead of wrapping as a closure.
    pub imported_vars: &'a std::collections::HashSet<String>,
    pub imported_object_literals:
        &'a std::collections::HashMap<String, crate::codegen::ImportedObjectLiteral>,

    /// Compile-time constant values for specific module globals. When a
    /// global is a known compile-time constant (e.g., `__platform__`),
    /// its LocalId maps to the constant f64 value here. `lower_if` checks
    /// this to constant-fold comparisons like `if (__platform__ === 1)`
    /// and skip emitting dead branches — essential because those branches
    /// may reference extern FFI functions that don't exist on the current
    /// target (e.g., iOS-only `hone_get_documents_dir` on macOS).
    pub compile_time_constants: &'a std::collections::HashMap<u32, f64>,
    /// Effective LLVM target triple for this compile. Used by a few
    /// platform-sensitive Node compatibility folds.
    pub target_triple: &'a str,
    /// App metadata backing compile-time `perry/system` introspection APIs.
    pub app_metadata: &'a AppMetadata,

    /// Scalar-replaced non-escaping objects. When `let p = new Point(x, y)`
    /// and `p` never escapes, instead of heap-allocating, each field gets a
    /// stack alloca. Map: local_id → (field_name → alloca_slot).
    /// PropertyGet/PropertySet on these locals load/store from the allocas.
    pub scalar_replaced: std::collections::HashMap<u32, std::collections::HashMap<String, String>>,

    /// Exact closed POD record locals lowered to verifier-backed native stack
    /// bytes. The ordinary JS slot for the same local holds the lazily
    /// materialized object, initialized to undefined until a dynamic escape.
    pub pod_records: std::collections::HashMap<u32, crate::native_value::PodLocal>,

    /// Native-arena-backed packed POD record views. The ordinary JS slot holds
    /// the small GC-visible wrapper; native-call lowering consumes this map to
    /// emit the paired `(data_ptr, record_count)` ABI slots.
    pub pod_views: std::collections::HashMap<u32, crate::native_value::PodViewLocal>,

    /// Stack for tracking which local is the target of a scalar-replaced
    /// constructor being inlined. Pushed when entering a scalar-replaced
    /// ctor body, popped on exit. PropertySet on `this` inside the ctor
    /// routes to the alloca in `scalar_replaced[top]`.
    /// Non-empty exactly while `this` names a scalar-replaced binding: an
    /// inlined construction with a heap instance (`lower_call::new`) sets it
    /// aside for its extent.
    pub scalar_ctor_target: Vec<u32>,

    /// Non-escaping `new` locals identified by escape analysis. Maps
    /// local_id → class_name for `let p = new Point(...)` where `p`
    /// is only used in PropertyGet/PropertySet. The Stmt::Let lowering
    /// intercepts these to emit scalar-replaced field allocas.
    pub non_escaping_news: std::collections::HashMap<u32, String>,

    /// LIFE G1: the body's lifetime claims (`collectors::life_claims`).
    pub life_claims: std::sync::Arc<crate::collectors::life_claims::LifeClaims>,

    /// Fields that are actually observed on each scalar-replaced `new` local.
    /// For synthetic anonymous-shape classes, `Stmt::Let` can allocate only
    /// these slots while still evaluating constructor args/stores for side
    /// effects.
    pub non_escaping_new_used_fields:
        std::collections::HashMap<u32, std::collections::HashSet<String>>,

    /// Scalar-replaced non-escaping array literals. When `let arr =
    /// [a, b, c]` and `arr` is only read at constant indices (and for
    /// `.length`), each slot becomes a stack alloca. Map: local_id →
    /// `[slot_0, slot_1, ..., slot_(N-1)]`. IndexGet on
    /// `LocalGet(id), Integer(k)` loads directly from `slots[k]`, and
    /// `PropertyGet LocalGet(id), "length"` folds to the constant N.
    pub scalar_replaced_arrays: std::collections::HashMap<u32, Vec<String>>,

    /// Scalar-replaced string-split parts whose only observed property is
    /// `.length`. These slots hold the already-boxed numeric length, allowing
    /// PropertyGet to bypass construction of a temporary StringHeader.
    pub scalar_replaced_split_part_lengths:
        std::collections::HashMap<u32, std::collections::HashMap<u32, String>>,

    /// A non-escaping uppercase result represented by a slot holding its
    /// original receiver. Only fused string operations may consume it.
    pub scalar_replaced_uppercase_sources: std::collections::HashMap<u32, String>,

    /// Shadow-frame slot reserved for a scalar-replacement alloca, keyed by
    /// the alloca's SSA name (#6968). These allocas belong to no HIR local,
    /// so `collect_pointer_typed_locals` cannot see them and the frame is
    /// grown on demand — see `expr::scalar_slot_root`. Populated the first
    /// time a possibly-pointer value is stored into the alloca; a field that
    /// only ever holds numbers never appears here and costs nothing.
    pub scalar_slot_shadow_slots: std::collections::HashMap<String, u32>,

    /// Non-escaping array literals identified by escape analysis. Maps
    /// local_id → length. Used by the Stmt::Let lowering to intercept
    /// `let arr = [a, b, c]` and emit per-index allocas instead of a
    /// heap array, and by `.length` reads to fold to the constant.
    pub non_escaping_arrays: std::collections::HashMap<u32, u32>,
    pub non_escaping_array_used_indices:
        std::collections::HashMap<u32, std::collections::HashSet<u32>>,
    pub non_escaping_array_length_only_indices:
        std::collections::HashMap<u32, std::collections::HashSet<u32>>,
    pub fusible_uppercase_locals: std::collections::HashSet<u32>,
    /// Locals proven to have only scalar suffix consumers.
    pub suffix_cursor_locals: std::collections::HashSet<u32>,
    /// Stack storage holds byte/UTF-16 offsets only, never a GC pointer.
    pub suffix_cursors: std::collections::HashMap<u32, String>,
    /// Parameters the body never rebinds, each with its lazily allocated
    /// `charCodeAt` cursor (`lower_string_method/char_code_at.rs`). The slot
    /// holds byte/UTF-16 offsets only, never a GC pointer.
    pub utf16_cursors: std::collections::HashMap<u32, Option<String>>,

    /// Non-escaping object literals identified by escape analysis. Maps
    /// local_id → field names (declaration order, deduplicated). Used by
    /// the Stmt::Let lowering to intercept `let o = { a: x, b: y }` and
    /// emit per-field allocas. PropertyGet/Set on the local's fields
    /// already resolve through `scalar_replaced`, so no separate read path
    /// is required.
    pub non_escaping_object_literals: std::collections::HashMap<u32, Vec<String>>,
    pub non_escaping_object_literal_used_fields:
        std::collections::HashMap<u32, std::collections::HashSet<String>>,

    /// (Issue #50) Module-level const 2D int arrays folded into a flat
    /// `[N x i32]` LLVM constant. Maps local_id → (flat_global_name, rows,
    /// cols). Populated at module compile, before any function lowering.
    /// The `IndexGet` lowering uses this to replace
    /// `IndexGet(IndexGet(LocalGet(id), i), j)` with a direct GEP + load
    /// of the flat global, eliminating the arena pointer chase and the
    /// per-access NaN-box unwrap.
    pub flat_const_arrays: &'a std::collections::HashMap<u32, FlatConstInfo>,

    /// Clamp-pattern function IDs. Call sites emit smin/smax inline.
    pub clamp3_functions: &'a std::collections::HashSet<u32>,
    pub clamp_u8_functions: &'a std::collections::HashSet<u32>,
    pub integer_returning_functions: &'a std::collections::HashSet<u32>,
    pub i32_identity_functions: &'a std::collections::HashSet<u32>,
    /// #7286 lever (c): parameter LocalId → interprocedural integer range,
    /// consulted by `int_range_for_local` as the last resort. Entries exist
    /// only for parameters proven never to be written or rebound anywhere in
    /// the module, so no per-statement invalidation is needed.
    pub param_int_ranges: &'a crate::collectors::ParamIntRanges,
    pub typed_f64_functions: &'a std::collections::HashSet<u32>,
    pub typed_i32_functions: &'a std::collections::HashSet<u32>,
    pub typed_string_functions: &'a std::collections::HashSet<u32>,
    pub typed_i1_functions: &'a std::collections::HashSet<u32>,
    pub typed_i1_function_param_reps:
        &'a std::collections::HashMap<u32, Vec<crate::codegen::TypedParamRep>>,
    pub typed_f64_methods: &'a std::collections::HashSet<(String, String)>,
    pub typed_i32_methods: &'a std::collections::HashSet<(String, String)>,
    pub typed_f64_receiver_methods:
        &'a std::collections::HashMap<(String, String), crate::codegen::TypedReceiverMethodInfo>,
    pub typed_i1_methods: &'a std::collections::HashSet<(String, String)>,
    pub typed_string_methods: &'a std::collections::HashSet<(String, String)>,
    pub typed_i1_method_param_reps:
        &'a std::collections::HashMap<(String, String), Vec<crate::codegen::TypedParamRep>>,
    pub typed_f64_closures: &'a std::collections::HashSet<u32>,
    /// R-CLOSURE-SIG: closures with a typed `C$sig` body (CrossModuleCtx).
    pub closure_signatures: &'a std::collections::HashMap<u32, crate::codegen::FactsSignature>,
    pub typed_i32_closures: &'a std::collections::HashSet<u32>,
    pub typed_i1_closures: &'a std::collections::HashSet<u32>,
    pub typed_i1_closure_param_reps:
        &'a std::collections::HashMap<u32, Vec<crate::codegen::TypedParamRep>>,
    pub typed_string_closures: &'a std::collections::HashSet<u32>,
    pub typed_closure_capture_reps:
        &'a std::collections::HashMap<u32, Vec<crate::codegen::TypedParamRep>>,

    /// True if `perry_transform::unroll_static_loops` expanded any
    /// static-trip-count for-loop in the function this FnCtx is lowering
    /// (or in `module.init` for the module-init lowering). Read by the
    /// channel-vector SIMD reduction gate in `lower_stmts` to decide
    /// whether to skip the manual `<4 x i32>` reduction in favour of
    /// LLVM's auto-vectorizer + constant-folding. The unroll exposes the
    /// kernel coefficients as compile-time literals; the manual SIMD
    /// pre-commits to a `<4 x i32>` shape that fights LLVM's freedom to
    /// pick mul-by-shift / mul-by-1-elimination across the unrolled
    /// body. See `image_convolution`'s blur kernel: post-unroll without
    /// manual SIMD = 310-320 ms vs with manual SIMD = 350-360 ms.
    pub was_unrolled: bool,

    /// (Issue #51) Counter for per-site inline cache globals.
    pub ic_site_counter: u32,

    /// (Issue #51) Names of IC globals created during lowering. After
    /// the function is emitted, the caller emits one
    /// [`inline_cache_global_definition`] — `@<name> = private global ptr
    /// null`, an 8-byte slot the runtime fills with an arena cache on the
    /// site's first priming miss (#9708) — for each entry.
    pub ic_globals: Vec<String>,

    /// Issue #179 typed-parse: raw rodata globals emitted by
    /// `JsonParseTyped` codegen. Each entry is the full LLVM IR line
    /// `@<name> = private unnamed_addr constant [N x i8] c"..."` to
    /// append after the function finishes. Mirrors the `ic_globals`
    /// drain pattern. Globals use `ic_site_counter` as their module-wide site
    /// identity: function bodies can be emitted more than once (for example a
    /// specialised ABI body plus its boxed body), so a per-function counter
    /// would collide across those emissions.
    pub typed_parse_rodata: Vec<String>,

    /// The declaration being lowered whose closure a birth table already bore
    /// and stored (`closure_births::try_lower_let_run`): its `Stmt::Let`
    /// records every fact as usual but skips the birth and the store.
    pub born_let: Option<u32>,

    /// (Issue #50) Per-function row aliases. When a function declares
    /// `let krow = X[i]` where `X` is in `flat_const_arrays`, this map
    /// records `krow_id → (X_id, <i32 slot of the row>)`. The
    /// `IndexGet` lowering then recognises `krow[j]` as a flat-const
    /// access and emits the same fast path as the inline `X[i][j]`
    /// shape.
    pub array_row_aliases: std::collections::HashMap<u32, (u32, String)>,

    /// Pre-computed `ptr`-typed data-base-pointer slots for Buffer/Uint8Array
    /// locals. When HIR facts prove a non-mutable local owns a fresh u8 buffer,
    /// the lowering computes the data pointer (handle + 8, past the
    /// BufferHeader) once and stores it in a
    /// `ptr`-typed alloca. `Uint8ArrayGet/Set` then emits
    /// `getelementptr inbounds i8, ptr %base, i32 %idx` instead of the
    /// `inttoptr(handle + offset)` chain — giving LLVM proper pointer
    /// provenance so the LoopVectorizer can identify array bounds and
    /// auto-vectorize.
    ///
    /// Value: `(ptr_alloca, alias_scope_idx)` — the scope index is used
    /// to attach `!alias.scope` / `!noalias` metadata that proves
    /// different buffers don't alias (fixes the vectorizer's "unsafe
    /// dependent memory operations" remark).
    pub buffer_data_slots: std::collections::HashMap<u32, (String, u32)>,
    /// Local owner-handle aliases for native arenas. Values are canonical
    /// owner local ids used by native-owned typed-array view proof state.
    pub native_arena_owner_aliases: std::collections::HashMap<u32, u32>,
    /// Owner-handle aliases whose canonical owner is path-dependent after
    /// control-flow merge. Hazards through these locals conservatively
    /// invalidate every native-owned view.
    pub native_arena_ambiguous_owner_aliases: std::collections::HashSet<u32>,
    /// Benchmark/debug switch that forces tracked buffers through the existing
    /// helper fallback instead of native GEP/load/store lowering.
    pub disable_buffer_fast_path: bool,
    /// This module contains a shape barrier such as `Object.defineProperty`.
    /// Native Buffer/TypedArray views normally read `.length` straight from
    /// their header, but a barrier can install an own `length` property that
    /// must win over that intrinsic slot. Such modules route the read through
    /// the ordinary property-semantic helper instead.
    pub module_has_shape_barrier_sites: bool,
    /// LocalId facts of the form `n = min(src.length, dst.length)`.
    pub min_length_bounds: std::collections::HashMap<u32, Vec<u32>>,
    /// Loop-local facts proving a buffer index is bounded inside the current
    /// loop body.
    pub bounded_buffer_index_pairs: Vec<BoundedBufferIndex>,
    /// Branch/loop-condition facts proving `index + width <= view.length`.
    /// These are scoped like loop facts and consumed only for accesses whose
    /// required width does not exceed the guarded width.
    pub guarded_buffer_index_pairs: Vec<GuardedBufferIndex>,
    pub buffer_hazard_reasons: std::collections::HashMap<u32, MaterializationReason>,
    /// Local aliases that preserve an i32 index, e.g. `const j = i | 0`.
    pub native_i32_aliases: std::collections::HashMap<u32, u32>,
    /// Immutable numeric aliases used by the range-based buffer proof. These
    /// remain HIR expressions so loop-local range facts can be applied at the
    /// eventual access site.
    pub int_range_aliases: std::collections::HashMap<u32, perry_hir::Expr>,
    /// Locals of this body worth an i32 shadow of their ToInt32
    /// (`int32_shadow::plan`).
    pub int32_shadow_plan: std::collections::HashSet<u32>,
    /// Local id → the i32 slot holding its ToInt32 (`int32_shadow`).
    pub int32_shadows: std::collections::HashMap<u32, String>,
    /// Locals of this body worth a double shadow of their ToNumber
    /// (`number_shadow::plan`).
    pub number_shadow_plan: std::collections::HashSet<u32>,
    /// Local id → the double slot holding its ToNumber (`number_shadow`).
    pub number_shadows: std::collections::HashMap<u32, String>,
    /// i32 slots of the raw element word a `let` was initialized from
    /// (`int_twin`).
    pub int_twins: crate::expr::int_twin::Twins,
    /// R-REGION-VAR: counters whose `for (var j = a; ...)` head was lowered as
    /// the declaration in front of the loop.
    pub var_heads: std::collections::HashSet<u32>,
    /// Scoped local integer ranges derived from loop/while guards.
    pub int_range_facts: Vec<IntRangeFact>,
    /// Monotonic source for loop-local proof scopes. Loop exit removes only
    /// facts created with its exact scope id, so invalidation of older facts
    /// cannot make newer inner-loop facts survive via shifted vector indices.
    pub next_loop_proof_scope_id: u32,
    /// Mutable locals known to be non-negative at the current point. While
    /// guards provide the upper bound; this set supplies the lower bound.
    pub nonnegative_integer_locals: std::collections::HashSet<u32>,
    /// Those of them that the statement list being lowered made one
    /// (`range_facts::start_nonnegative`): they end with the list.
    pub nonnegative_integer_starts: std::collections::HashSet<u32>,
    /// #10509: synthesized `arguments` locals whose slot holds the caller's
    /// raw argument bundle because the prologue proved the Arguments object
    /// unobservable (`codegen::arguments::arguments_elision`). Their
    /// `.length` and `[k]` reads lower through `codegen::arguments`.
    pub elided_arguments:
        std::collections::HashMap<u32, crate::codegen::arguments::ElidedArguments>,
    /// Native representation records drained into `LlModule` after this
    /// function/method/closure/module-init body has been lowered.
    pub native_rep_records: Vec<NativeRepRecord>,
    /// Immutable locals whose initializer creates a fresh u8 buffer backing
    /// store. Collected once as a HIR fact and consumed by Let lowering to seed
    /// direct data-pointer slots plus noalias metadata.
    pub known_noalias_buffer_locals: &'a std::collections::HashSet<u32>,
    /// The `known_noalias_buffer_locals` no use can hand to code that reads
    /// their `.buffer`: only these keep a trusted view
    /// (`stmt/let_buffer_views.rs`).
    pub sealed_buffer_locals: &'a std::collections::HashSet<u32>,
    /// Exposed only by statements of their own body: their views stay trusted
    /// until `lower_stmt` meets the first statement that may expose them.
    pub late_exposed_buffer_locals: &'a std::collections::HashSet<u32>,
    /// Buffer alias scopes of this function: ids continue the module's
    /// metadata id counter (`LlModule::buffer_alias_scope_allocator`) and
    /// are committed back after the body lowers (closes #71).
    pub buffer_alias_scopes: crate::module::BufferAliasScopes,
}

#[derive(Clone)]
pub(crate) struct TrustedBoxCapturePtr {
    /// Integer form used as the write-barrier parent: the box itself, or the
    /// scope object that holds the binding's slot.
    pub bits: String,
    /// Opaque LLVM pointer used by direct box-cell loads and stores.
    pub ptr: String,
    /// Integer address of the cell (`bits` for a box, `bits + 8 * index` for
    /// a scope slot), for the trusted accessor's cold TDZ arm.
    pub cell_bits: String,
    /// Whether `bits` was loaded from a frame root (the reload pass re-reads
    /// it below each collection point). An unrooted entry is a plain load.
    pub rooted: bool,
}

/// (Issue #50) Info about a flat-folded const 2D int array.
#[derive(Debug, Clone)]
pub struct FlatConstInfo {
    pub global_name: String,
    pub rows: usize,
    pub cols: usize,
}

/// Per-module i18n table snapshot used by the LLVM codegen to resolve
/// `Expr::I18nString` against the default locale at compile time.
///
/// `translations` is a flat 2D array `[locale_idx * key_count + string_idx]`
/// matching `perry_transform::i18n::I18nStringTable::translations`. The
/// codegen uses `default_locale_idx` to pick a row.
#[derive(Debug, Clone)]
pub struct I18nLowerCtx {
    pub translations: Vec<String>,
    pub key_count: usize,
    pub default_locale_idx: usize,
    /// Configured locale codes in string-table row order (e.g.
    /// `["en", "de", "fr"]`). Used by the `Expr::I18nString` lowering to
    /// emit the runtime locale-index lookup for keys whose translations
    /// differ between locales, and by the entry `main` prelude to bake
    /// the `perry_i18n_init` locale registration.
    pub locale_codes: Vec<String>,
    /// `[i18n.currencies]` overrides from perry.toml as sorted
    /// `(locale, ISO 4217 code)` pairs. Baked into the entry `main`
    /// prelude's `perry_i18n_set_currencies` call; empty when the project
    /// doesn't configure the table.
    pub currencies: Vec<(String, String)>,
}

#[derive(Clone, Debug)]
pub(crate) struct VersionedIndexedArrayFact {
    pub local_id: u32,
    pub local_slot: String,
    pub expected_fingerprint: String,
}

#[derive(Clone, Debug)]
pub(crate) struct VersionedIndexedMethodFact {
    pub class_name: String,
    pub method_name: String,
    pub this_slot: String,
    pub expected_class_id: String,
    pub expected_shape_id: String,
}

#[derive(Clone, Debug)]
pub(crate) enum VersionedIndexedGuardMode {
    Fingerprints,
    CallbackDeopt {
        callback_local_id: u32,
        callback_arity: usize,
        target: String,
        context: String,
    },
}

#[derive(Clone, Debug)]
pub(crate) struct VersionedIndexedLoopFact {
    pub counter_local_id: u32,
    pub falsy_local_id: Option<u32>,
    pub side_exit_label: String,
    pub arrays: Vec<VersionedIndexedArrayFact>,
    pub method: VersionedIndexedMethodFact,
    pub guard_mode: VersionedIndexedGuardMode,
    /// Populated by the iteration-entry revalidation block. These SSA handles
    /// dominate the complete fast body and are never retained across the loop
    /// callback/back edge.
    pub live_array_handles: std::collections::HashMap<u32, String>,
}

#[derive(Clone, Debug)]
pub(crate) struct StablePackedNumericAccess {
    /// One preheader-derived element-zero base for a mode-2 Array-subclass
    /// prefix proven wholly inline or wholly spilled. When present, indexed
    /// reads need no per-element storage-kind selection.
    pub contiguous_base: Option<String>,
    /// Whether the admitted receiver is a plain Array rather than an
    /// Array-subclass object.
    pub is_plain: String,
    /// Address immediately before element zero for a plain Array.
    pub plain_base: String,
    /// Number of admitted Array-subclass elements stored inline.
    pub object_inline_count: String,
    /// Address immediately before element zero in inline object storage.
    pub object_inline_base: String,
    /// Address immediately before element zero in spill object storage.
    pub object_spill_base: String,
}

#[derive(Clone, Debug)]
pub(crate) struct StablePackedReadCache {
    /// The cache is keyed by the scalar loop counter rather than assumed to
    /// expire on the back edge. This remains correct through `continue` edges
    /// and lets LLVM promote all three slots without relying on block layout.
    pub valid_slot: String,
    pub counter_slot: String,
    /// A boxed JS value. It is not a GC root: any call that could move a
    /// pointer dirties the associated proof before entering the callee, and a
    /// dirty cache is never loaded.
    pub value_slot: String,
    /// Canonical unsigned entity index paired with `value_slot`. Present only
    /// when admission proved every element is an exact `u32`; consumers can
    /// then reuse the native index without repeating ToUint32 conversion.
    pub u32_slot: Option<String>,
    /// Compile-time source-order state. The first lowered occurrence only
    /// populates the slots; later occurrences emit a runtime hit/miss test.
    pub has_producer: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct StablePackedLoopFact {
    pub counter_local_id: u32,
    pub array_local_id: u32,
    pub side_exit_label: String,
    pub descriptor: String,
    /// Boxed bound passed to the runtime guard (`-1` requests live length).
    pub bound: String,
    /// Live-length versions must observe growth as well as shrink. The
    /// iteration guard compares its refreshed bound with this admitted value
    /// and side-exits when they differ.
    pub admitted_bound: String,
    pub live_length_bound: bool,
    /// Captured receivers cannot keep a raw address across calls in the loop
    /// body. They reload the closure slot and revalidate before the first
    /// indexed effect of every iteration.
    pub revalidate_each_iteration: bool,
    /// A nested receiver derived from an outer guarded read may have pure
    /// compiler temporaries before its first indexed use. Revalidate at that
    /// use, after those temporaries, so none of their runtime loads can leave a
    /// stale raw address.
    pub revalidate_before_indexed_read: bool,
    /// Path-sensitive validity bit for a nested-derived raw receiver. Calls
    /// set it before entering the callee; a successful exact revalidation
    /// clears it. LLVM promotes the compiler-private alloca to SSA, so the
    /// clean hot arm is one branch and no runtime call.
    pub revalidation_dirty_slot: Option<String>,
    /// Non-root cache paired with `revalidation_dirty_slot`. It is read only
    /// on the clean arm; a call dirties the proof before a moving collection,
    /// and successful revalidation refreshes this word before clearing it.
    pub revalidation_live_raw_slot: Option<String>,
    /// One exact `array[counter]` result shared by repeated occurrences in the
    /// same source iteration. A hit additionally requires a clean revalidation
    /// proof, so observable calls force an exact reread at the next occurrence.
    pub repeated_read_cache: Option<StablePackedReadCache>,
    pub live_receiver_handle: Option<String>,
    /// Admission scanned the complete indexed range and proved every value is
    /// an untagged IEEE Number. This is requested only when the indexed value
    /// appears below a numeric operator in the cloned body.
    pub numeric_elements: bool,
    /// Every read under this fact yields a Number, on its fallback path too.
    /// `numeric_elements` alone covers the direct arm: a read that failed its
    /// revalidation yields whatever the element holds by then.
    pub numeric_on_every_path: bool,
    /// The current guarded typed-array clone uses `array[counter]` as an
    /// element key. Its first source occurrence validates and canonicalizes
    /// the value to `u32`; repeated occurrences reuse those native bits.
    pub u32_index_elements: bool,
    /// Minimum immutable length of every pairwise-distinct admitted component
    /// column. The entity guard checks its canonical index against this once,
    /// allowing every component access in the iteration to be unchecked.
    pub u32_component_bound: Option<String>,
    /// Equal-length component admission makes an out-of-range entity a
    /// no-effect iteration: every typed-array read is `undefined` and every
    /// store is ignored. Branch directly to this loop's update rather than
    /// restarting the generic clone and replaying earlier effects.
    pub u32_out_of_bounds_label: Option<String>,
    /// Preheader-derived numeric storage bases. Admission proved the complete
    /// range is raw f64 and the call-free clone keeps these addresses stable.
    pub numeric_access: Option<StablePackedNumericAccess>,
    /// Immutable locals initialized from this loop's guarded direct indexed
    /// read. They may seed a nested candidate only while this fast-loop fact
    /// is active.
    pub derived_locals: std::collections::HashSet<u32>,
    /// Immutable locals initialized from a proven Uint32Array view read in
    /// this clone. Their ordinary JS slot still stores the exact Number, while
    /// native stores may consume it with ToUint32 semantics without falling
    /// back to the dynamic typed-array setter.
    pub u32_view_derived_locals: std::collections::HashMap<u32, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PackedNumericLoopKind {
    F64,
    I32,
    U32,
}

impl PackedNumericLoopKind {
    pub(crate) fn array_kind_label(self) -> &'static str {
        match self {
            Self::F64 => "packed_f64",
            Self::I32 => "packed_i32",
            Self::U32 => "packed_u32",
        }
    }

    pub(crate) fn loop_label(self) -> &'static str {
        match self {
            Self::F64 => "packed_f64",
            Self::I32 => "packed_i32",
            Self::U32 => "packed_u32",
        }
    }

    pub(crate) fn guard_expr_kind(self) -> &'static str {
        match self {
            Self::F64 => "PackedF64LoopGuard",
            Self::I32 => "PackedI32LoopGuard",
            Self::U32 => "PackedU32LoopGuard",
        }
    }

    pub(crate) fn guard_consumer(self) -> &'static str {
        match self {
            Self::F64 => "packed_f64_loop_guard",
            Self::I32 => "packed_i32_loop_guard",
            Self::U32 => "packed_u32_loop_guard",
        }
    }

    pub(crate) fn fallback_consumer(self) -> &'static str {
        match self {
            Self::F64 => "packed_f64_loop_fallback",
            Self::I32 => "packed_i32_loop_fallback",
            Self::U32 => "packed_u32_loop_fallback",
        }
    }

    pub(crate) fn load_expr_kind(self) -> &'static str {
        match self {
            Self::F64 => "PackedF64LoopLoad",
            Self::I32 => "PackedI32LoopLoad",
            Self::U32 => "PackedU32LoopLoad",
        }
    }

    pub(crate) fn load_consumer_f64(self) -> &'static str {
        match self {
            Self::F64 => "packed_f64_loop_load",
            Self::I32 => "packed_i32_loop_load_f64",
            Self::U32 => "packed_u32_loop_load_f64",
        }
    }

    pub(crate) fn store_expr_kind(self) -> &'static str {
        match self {
            Self::F64 => "PackedF64LoopStore",
            Self::I32 => "PackedI32LoopStore",
            Self::U32 => "PackedU32LoopStore",
        }
    }

    pub(crate) fn store_consumer(self) -> &'static str {
        match self {
            Self::F64 => "packed_f64_loop_store",
            Self::I32 => "packed_i32_loop_store",
            Self::U32 => "packed_u32_loop_store",
        }
    }

    pub(crate) fn store_side_exit_consumer(self) -> &'static str {
        match self {
            Self::F64 => "packed_f64_loop_store_side_exit",
            Self::I32 => "packed_i32_loop_store_side_exit",
            Self::U32 => "packed_u32_loop_store_side_exit",
        }
    }

    pub(crate) fn store_guard_detail(self) -> &'static str {
        match self {
            Self::F64 => "packed_f64_loop_store_guard",
            Self::I32 => "packed_i32_loop_store_guard",
            Self::U32 => "packed_u32_loop_store_guard",
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct PackedF64LoopFact {
    pub index_local_id: u32,
    pub array_local_id: u32,
    pub scope_id: u32,
    pub guard_id: String,
    pub store_side_exit_label: String,
    pub array_kind: PackedNumericLoopKind,
    /// #6011: true when the guard that established this fact was the
    /// hole-tolerant *range* guard (`js_typed_feedback_packed_f64_range_loop_
    /// guard`): slots inside the guarded index window are raw-f64 numbers OR
    /// `TAG_HOLE`. Inline loads must hole-check and side-exit to
    /// `store_side_exit_label` on a hole; inline stores must runtime-check the
    /// RHS is numeric bits (side-exiting otherwise) and skip the per-iteration
    /// store guard — the range guard already proved bounds and mutability.
    pub allow_holes: bool,
    /// True when a *range* guard (hole-tolerant or dense) validated the whole
    /// constant-offset index window `[start + min_offset, bound + max_offset)`
    /// at loop entry — `arr[i ± c]` loads may use non-zero offsets even
    /// without hole tolerance (`allow_holes: false` + `window_validated: true`
    /// is the dense range loop: the window is additionally hole-free, so
    /// loads carry no hole check at all).
    pub window_validated: bool,
    /// #9253: reads on this receiver may use an AFFINE index — an
    /// integer-producing expression over the loop counter and loop-invariant
    /// integer locals (`a[i * size + k]`). The entry guard proved the receiver
    /// only, so every such read pays an inline `icmp ult idx, len` against the
    /// live length and takes `store_side_exit_label` when it fails.
    ///
    /// The matcher admits the loop only when EVERY tracked access qualifies,
    /// so a lowering that finds this flag set may trust that the index shape in
    /// front of it was the one admitted.
    pub affine_indices: bool,
}

/// Element storage a masked-window fact's entry guard proved (#6750
/// follow-up). The plain tier keeps deriving the slot address from the boxed
/// array handle; the typed-array tiers load through the data pointer the
/// preheader probe hoisted (`js_typed_array_masked_window_data_ptr` — stable
/// for the whole call-free fast copy).
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum MaskedWindowElem {
    /// Plain array with raw-f64 numeric slots: `handle + 8 + idx * 8`.
    PlainF64,
    /// Int32Array: `load i32` at `data_ptr + idx * 4`; every element is an
    /// exact i32 by construction.
    TaI32 { data_ptr: String },
    /// Uint32Array: `load i32` at `data_ptr + idx * 4`, materialized
    /// UNSIGNED (`uitofp`) — elements may exceed `i32::MAX`, so the fact
    /// never sets `values_i32`.
    TaU32 { data_ptr: String },
    /// Float64Array: `load double` at `data_ptr + idx * 8`.
    TaF64 { data_ptr: String },
}

/// The pointer-masked receiver handle for a packed-lane access: the cached
/// pre-masked value when the clone hoisted it, else the inline
/// bitcast-and-mask. One i64 load vs two ALU ops — the win is that the load
/// is loop-invariant to LLVM while the mask of a poll-refreshed phi is not.
pub(crate) fn receiver_descriptor_handle_i64(
    ctx: &mut FnCtx<'_>,
    arr_id: Option<u32>,
    arr_box: &str,
) -> String {
    if let Some(id) = arr_id {
        if let Some(slot) = ctx
            .receiver_descriptors
            .base_handle_slot(id)
            .map(str::to_owned)
        {
            return ctx.block().load(crate::types::I64, &slot);
        }
    }
    let blk = ctx.block();
    let bits = blk.bitcast_double_to_i64(arr_box);
    blk.and(crate::types::I64, &bits, crate::nanbox::POINTER_MASK_I64)
}

/// Read-only masked-index window fact for the dense packed-f64 range loop:
/// the entry guard (`js_typed_feedback_packed_f64_range_loop_guard_dense`
/// for the plain tiers, `js_typed_feedback_masked_window_ta_kind` for the
/// typed-array tiers) proved `array_local_id` is a numeric array whose
/// `[min_idx, max_idx_exclusive)` slots are all in-bounds numbers (no holes).
/// Any read whose index has a static value window inside this range (e.g.
/// `S[x & 1023]`, `S[256 + ((x >>> 16) & 0xff)]` — see
/// `collectors::static_index_window`) lowers to a bare element load whose
/// width/signedness follows `elem`.
#[derive(Debug, Clone)]
pub(crate) struct MaskedWindowArrayFact {
    pub array_local_id: u32,
    pub scope_id: u32,
    pub guard_id: String,
    pub min_idx: i64,
    pub max_idx_exclusive: i64,
    /// True in the i32-tier fast copies: the guard proved every window slot
    /// holds an i32-representable integer (plain dense-i32 tier), or the
    /// element type is exactly i32 (Int32Array tier), so loads may
    /// materialize elements as native `i32`.
    pub values_i32: bool,
    /// Storage layout the guard proved — selects the inline load shape.
    pub elem: MaskedWindowElem,
    /// True only in a dense fast-loop scope whose matcher admitted masked
    /// STORES (plain-f64 tier, `values_i32 == false`): the body walk proved
    /// every store's RHS produces a genuine (unboxed) double by construction,
    /// so an in-window raw `store double` needs no value check, no side
    /// exit, no barrier, and cannot break the window's dense raw-f64 claim.
    /// The i32 tier and the TA tiers never set this — a store could break
    /// the i32 tier's all-slots-i32 materialization proof, and the TA tiers'
    /// hoisted data pointers serve reads only.
    pub allows_stores: bool,
    /// Plain-array tiers: an entry `i64` slot caching the array's element
    /// base (`array_elements_addr` of the validated handle). Written once
    /// after the guard and re-derived from the refreshed handle at every
    /// fired back-edge poll (`emit_armed_gc_loop_safepoint`), the clone's only
    /// collection point; nothing in the call-free clone can move the backing.
    /// `None` keeps the per-read derivation.
    pub elements_slot: Option<String>,
}

/// Read-only masked-index window over a plain array of boxed strings.
///
/// The fast-loop preheader validates the receiver shape, bounds, and every
/// slot's string tag. Its body is call/store-free apart from the accumulator
/// update, so the proof remains true until the scoped clone exits.
#[derive(Debug, Clone)]
pub(crate) struct StringWindowArrayFact {
    pub array_local_id: u32,
    pub scope_id: u32,
    pub min_idx: i64,
    pub max_idx_exclusive: i64,
}

/// #10123: where the fast clone's element index comes from.
///
/// The class-keyed arm admits [`Self::Counter`] only — the preheader's
/// `length >= bound` check is then exactly "the verified prefix covers every
/// index the loop reads". The other two arms index somewhere the trip count
/// says nothing about, so each carries its OWN preheader obligation (see
/// `expr::element_shape_guard::ElementShapeIndexBound`) and the fast clone
/// still pays no per-read bounds test.
///
/// The counter arm's obligation is also DROPPED for the other two, and that is
/// not an optimization: leaving it in made the whole shape-keyed arm dead on
/// its own benchmark, because `for (i = 0; i < 1000000; i++) sum +=
/// rows[7].id` over a 7,600-element array asks it to prove `length >=
/// 1000000`. See the `trip_ok` comment in the guard emitter.
#[derive(Debug, Clone)]
pub(crate) enum ElementShapeIndex {
    /// `arr[j]` — the counter, read from its canonical i32 slot.
    Counter,
    /// `arr[7]` — a compile-time constant in `0..=i32::MAX`. The preheader
    /// proved `length > k`.
    Constant(i64),
    /// `const d = j % m; … arr[d]` — the shape every sequential-access loop
    /// over a parsed record array is written in.
    ///
    /// `d` is VIRTUAL in the clone exactly like #7771's element binding: its
    /// `Let` emits an `srem i32` into `slot` (`stmt/let_stmt.rs`) instead of
    /// the generic `%` lowering, which would be a runtime call and would
    /// therefore DELETE the clone rather than slow it. The preheader proved
    /// `1 <= m <= length`, and the counter is non-negative, so
    /// `srem(counter, m)` is in `[0, length)` with no per-read test.
    DerivedMod {
        /// The `const` local the body binds; nothing else may read it.
        local_id: u32,
        /// i32 SSA value of the modulus, materialized in the preheader.
        modulus_i32: String,
        /// Entry-block i32 alloca the clone writes the derived index to.
        slot: String,
    },
    /// #10185: a LOOP-CARRIED index — `let c = …;` outside the loop,
    /// `c = (a*c + b) % m;` as the body's first statement, then `arr[c]` (or
    /// `const index = c; arr[index]`). The benchmark's `random` mode, and the
    /// shape every pseudo-random walk over a record array is written in.
    ///
    /// Unlike [`Self::DerivedMod`]'s `d`, `c` is a real mutable binding that is
    /// LIVE AFTER THE LOOP, so the clone owes a write-back. It pays it once per
    /// iteration, at the END of the iteration (`Carried::commit_slot`), which is
    /// also what makes the residual side exit correct: every exit from the
    /// middle of an iteration leaves the real slot holding the value it had at
    /// that iteration's ENTRY, so the slow clone re-runs the update exactly
    /// once. A write-back at the update site would double-apply the recurrence.
    Carried(Box<CarriedIndex>),
}

/// #10185: everything [`ElementShapeIndex::Carried`] needs, boxed to keep the
/// enum small.
#[derive(Debug, Clone)]
pub(crate) struct CarriedIndex {
    /// The `let` binding the recurrence advances.
    pub local_id: u32,
    /// `const index = c` — an optional alias the body may spell the subscript
    /// through. Also virtual: its `Let` emits nothing.
    pub alias_id: Option<u32>,
    /// `c' = (a*c + b) % m`, folded to one affine pair by the matcher. Both
    /// non-negative, and `|a| * i32::MAX + |b|` proven below 2^53 so the i64
    /// evaluation agrees with the f64 one JavaScript performs.
    pub coeff_a: i64,
    pub coeff_b: i64,
    /// i32 SSA value of the modulus, materialized in the preheader.
    pub modulus_i32: String,
    /// Entry-block i32 alloca holding the live carried value inside the clone.
    pub slot: String,
    /// The binding's REAL (NaN-boxed double) slot, written once per iteration
    /// after every side exit for that iteration has been passed.
    pub commit_slot: String,
}

/// #10185: the per-iteration element prefetch.
///
/// `rows[index].id + rows[index].name.length + (rows[index].active ? 1 : 0)`
/// reads ONE element three times. Without this each read repeats the element
/// load AND the residual header/ShapeId check, which is three branches and
/// three redundant loads per iteration. The prologue attached to the body's
/// leading virtual binding does both once and parks the masked element handle
/// in an entry alloca; every read is then a bare offset load plus the tag test
/// its own consumer needs.
///
/// It is also what makes a MULTI-READ body's side exit correct: every residual
/// exit now happens in the prologue, before any accumulator store has
/// committed, so resuming the iteration in the slow clone cannot double-apply
/// an earlier read.
#[derive(Debug, Clone)]
pub(crate) struct ElementPrefetch {
    /// The virtual binding whose lowering emits the prologue. Exactly one
    /// statement owns it, so a body with both a carried update and an alias
    /// emits it once.
    pub site_local_id: u32,
    /// Entry-block i64 alloca holding the masked element handle.
    pub handle_slot: String,
}

impl ElementShapeIndex {
    /// Does computing this index read the counter's canonical i32 slot?
    ///
    /// `Constant` is a literal, so the clone never touches the counter at all
    /// except for the trip test — which
    /// `lower_for_after_init_with_i32_bound` already falls back to a double
    /// compare for. This is why `for (i = 0; i < n; i++) sum += rows[7].id`
    /// gets a clone: its counter is neither index-used nor i32-bounded, so
    /// `stmt/let_stmt.rs` mints no i32 slot for it, and demanding one would
    /// have declined the benchmark's own `repeat` shape.
    ///
    /// The matcher, the fact lookup and the field lowering must all ask this
    /// same question: a lookup that answered `Some` for a read the lowering
    /// then declined would hand `is_numeric_expr` a raw-double promise the
    /// generic path does not keep.
    pub(crate) fn needs_counter_i32_slot(&self) -> bool {
        !matches!(
            self,
            ElementShapeIndex::Constant(_) | ElementShapeIndex::Carried(_)
        )
    }

    /// #10185: the locals whose `Let` / `LocalSet` the fast clone lowers
    /// VIRTUALLY for this index form. Nothing may read one of them bare inside
    /// the clone, and their shadow slots must not be cleared there.
    pub(crate) fn virtual_locals(&self) -> impl Iterator<Item = u32> + '_ {
        let (a, b) = match self {
            ElementShapeIndex::DerivedMod { local_id, .. } => (Some(*local_id), None),
            ElementShapeIndex::Carried(carried) => (Some(carried.local_id), carried.alias_id),
            _ => (None, None),
        };
        a.into_iter().chain(b)
    }
}

/// #10123: where one tracked property's value sits inside an element.
#[derive(Debug, Clone)]
pub(crate) enum ElementShapeFieldSlot {
    /// Class-keyed: the compile-time packed field index.
    Packed(u32),
    /// Shape-keyed: an i64 SSA value produced once in the preheader by
    /// `js_shape_ordinary_inline_slot_for_key`, proven non-negative there.
    Runtime(String),
}

/// #5093 / repsel #7480: one fact per (array, counter, versioned loop) — the
/// element-shape clone's licence to read `arr[i].field` with no guard.
///
/// Pushed only around the FAST clone of `lower_element_shape_versioned_for`
/// (`stmt/element_shape_loop.rs`). See that module for the full safety
/// argument; the short version is that the preheader proved
///
/// * `arr` is a genuine `GC_TYPE_ARRAY` (never an `Array` subclass, which is
///   a plain `ObjectHeader` — #7573/#7603),
/// * the runtime's homogeneous element-shape invariant holds for `arr` at
///   exactly `class_name`'s class id (`js_array_ensure_element_shape`),
/// * the verified prefix covers every index the loop reads,
///
/// and the lowering proved the fast clone is call-free, so nothing can revoke
/// the invariant or move the array while the clone runs.
///
/// #10123 added a second, SHAPE-keyed arm. It proves the same thing about a
/// different identity: the preheader asks
/// `js_array_ensure_element_shape_ordinary` for the exact ordinary ShapeId
/// every element carries, which is what a `JSON.parse`'d record array (class
/// 0, an ordinary birth shape) can prove and a class id is not. The three
/// facts the clone then reads per element — the slot index, the expected
/// ShapeId, and that the loaded word really is a Number — all come from that
/// arm's preheader instead of from a compile-time class.
#[derive(Debug, Clone)]
pub(crate) struct ElementShapeLoopFact {
    /// LocalId of the loop-invariant array the preheader guarded.
    pub array_local_id: u32,
    /// LocalId of the loop counter. It is the element index only when
    /// [`Self::index`] is [`ElementShapeIndex::Counter`]; it is always the
    /// local whose canonical i32 slot the clone reads.
    pub index_local_id: u32,
    /// #10123: how the clone computes the element index.
    pub index: ElementShapeIndex,
    /// #10185: the shared per-iteration element deref, when the body has a
    /// leading virtual binding to hang it off. `None` keeps #10123's per-read
    /// deref + residual check.
    pub elem_prefetch: Option<ElementPrefetch>,
    /// #10123: true when the preheader proved an exact ordinary ShapeId rather
    /// than a class id. The per-element residual check then drops the
    /// typed-layout conjunct (a parsed record's layout is
    /// `GC_LAYOUT_UNKNOWN`/pointer-free, never a typed layout) and adds a
    /// Number-tag test on the loaded word, because a shape proves which slot
    /// holds `field` but not what representation the value in it has.
    pub shape_keyed: bool,
    pub scope_id: u32,
    /// Class the preheader proved every element in the verified prefix has.
    pub class_name: String,
    /// SSA name of the elements base pointer (`arr_handle + 8`), derived in
    /// the preheader AFTER the guard call, so it cannot be a pre-move address.
    pub elements_base: String,
    /// SSA name of the hoisted canonical ShapeId load.
    pub expected_shape_id: String,
    /// Slow clone's preheader label. The per-element residual check (see
    /// `expr::element_shape_guard`) branches here on a miss; the slow clone
    /// re-executes the current iteration, which is safe because the matcher
    /// admits no body that commits an effect before the read.
    pub side_exit_label: String,
    /// E1--E5 containment plus the group-wide reachable-store proof establish
    /// the exact ShapeId, descriptor-free state, and raw-f64 layout for every
    /// field this clone reads. When true, no per-object residual is needed.
    pub statically_layout_proven: bool,
    /// property name -> the slot the clone reads it from. Class-keyed entries
    /// are compile-time packed indices validated by the matcher as declared
    /// raw-f64 candidates; shape-keyed ones are the preheader's live query
    /// results (#10123).
    pub fields: std::collections::BTreeMap<String, ElementShapeFieldSlot>,
    /// #10185: true when the fast clone lowers a body the matcher SYNTHESIZED
    /// (the K-statement accumulator fold, or the carried index's trailing
    /// write-back) rather than the source body. The function-wide
    /// shadow-slot-clear map is keyed by statement INDEX, so a rewritten body
    /// would attribute a clear to the wrong statement; the clone is call-free,
    /// so no collection can observe a slot inside it and the clears are simply
    /// suppressed there (`expr::emit_shadow_slot_clear`). The slow clone lowers
    /// the original body, with its original indices and its original clears.
    pub synthesized_body: bool,
    /// #7771: the body's `const r = arr[counter]` binding, when the matcher
    /// admitted the element-binding form. Inside the fast clone the `Let`
    /// itself emits nothing (`stmt/let_stmt.rs`) and every `r.field` read
    /// lowers through [`element_shape_loop_fact_for_property_get`]'s
    /// `LocalGet` arm; the slow clone, lowered after this fact is popped,
    /// binds `r` generically. `None` for the single-statement accumulator
    /// form.
    pub element_binding: Option<u32>,
}

/// Find the innermost active element-shape loop fact covering a
/// `PropertyGet`'s receiver: answers `Some((fact, packed_slot_index))` exactly
/// when `object.property` is a tracked `arr[counter].field` read inside an
/// element-shape fast clone.
///
/// The single entry point for the four sites that must agree about that read
/// — the field lowering itself
/// (`expr::property_get::lower_raw_f64_class_field_get_for_number_context`),
/// `type_analysis::is_numeric_expr`, `expr::binary`'s arithmetic-operand
/// router, and `wpfacts_access::prove`, which declines a tracked read. #7480 step 3 made the clone self-contained by routing all three
/// through the fact instead of through `receiver_class_name`, which by design
/// does not resolve an object-literal element type; the fact's own
/// `class_name` is therefore the authoritative answer rather than a filter on
/// one the caller supplies.
///
/// `(array, counter)` already identifies one loop — a counter local is minted
/// per `for`, and the matcher admits exactly one array per loop. Cheap
/// early-out first: outside a fast clone the fact vector is empty.
///
/// The **canonical-i32 counter slot is part of the predicate**, not a
/// precondition the caller re-checks. Answering `Some` is a promise that the
/// read really does take the bare-load lowering, and `is_numeric_expr` bets a
/// raw `double` on that promise: if the field lowering declined for want of an
/// i32 slot while the numeric predicate still said yes, the operand would be
/// consumed as a real double while the generic lowering handed back a NaN-boxed
/// value. The matcher declines the whole loop without that slot
/// (`lower_element_shape_versioned_for`), so today the two can't disagree —
/// asking here keeps them unable to disagree if the matcher is ever widened.
pub(crate) fn element_shape_loop_fact_for_property_get<'f>(
    ctx: &'f FnCtx<'_>,
    object: &perry_hir::Expr,
    property: &str,
) -> Option<(&'f ElementShapeLoopFact, &'f ElementShapeFieldSlot)> {
    use perry_hir::Expr;
    if ctx.element_shape_loop_facts.is_empty() {
        return None;
    }
    match object {
        Expr::IndexGet { object, index, .. } | Expr::RegionOut { object, index, .. } => {
            let Expr::LocalGet(array_local_id) = object.as_ref() else {
                return None;
            };
            ctx.element_shape_loop_facts.iter().rev().find_map(|fact| {
                if fact.array_local_id != *array_local_id
                    || (fact.index.needs_counter_i32_slot()
                        && !ctx.i32_counter_slots.contains_key(&fact.index_local_id))
                {
                    return None;
                }
                // #10123: the index SPELLING must be the one the fact's
                // preheader discharged a bounds obligation for. A fact built
                // for `arr[7]` says nothing about `arr[j]` in the same body,
                // and the matcher's one-index-form rule means a body mixing
                // them was never admitted — this is what keeps that true at
                // the read.
                let spelled = match (&fact.index, index.as_ref()) {
                    (ElementShapeIndex::Counter, Expr::LocalGet(id)) => *id == fact.index_local_id,
                    (ElementShapeIndex::Constant(k), Expr::Integer(n)) => *n == *k,
                    (ElementShapeIndex::DerivedMod { local_id, .. }, Expr::LocalGet(id)) => {
                        *id == *local_id
                    }
                    // #10185: `arr[c]` and `const index = c; arr[index]` are
                    // the same subscript — the alias is virtual, so both
                    // spellings read the carried slot the preheader bounded.
                    (ElementShapeIndex::Carried(carried), Expr::LocalGet(id)) => {
                        *id == carried.local_id || carried.alias_id == Some(*id)
                    }
                    _ => false,
                };
                if !spelled {
                    return None;
                }
                fact.fields.get(property).map(|slot| (fact, slot))
            })
        }
        // #7771: `r.field` through the clone's element binding. The matcher
        // pinned `r = arr[counter]` as the body's first statement, so this is
        // the same tracked element access spelled through the binding. The
        // counter-slot obligation is checked against the fact's own counter,
        // because the binding form carries no index expression at the read.
        Expr::LocalGet(recv_id) => ctx.element_shape_loop_facts.iter().rev().find_map(|fact| {
            if fact.element_binding != Some(*recv_id)
                || !ctx.i32_counter_slots.contains_key(&fact.index_local_id)
            {
                return None;
            }
            fact.fields.get(property).map(|slot| (fact, slot))
        }),
        _ => None,
    }
}

mod array_iteration;
mod inline_cache_global;
pub(crate) use array_iteration::{array_iteration_facts, array_program_facts};
pub(crate) use inline_cache_global::{inline_cache_global_definition, inline_cache_global_name};

/// Record a cold-arm bailout for a compiler-private versioned-loop callback.
/// The stack context is `[counter_slot_ptr, original_bound, resume_index]` as
/// three i64 words. The first cold arm stores `counter + 1` and poisons the
/// private i32 counter to `bound - 1`; the caller's ordinary update advances
/// it to `bound`, so the existing loop condition exits without a hot-path
/// check. Later cold arms in the same callback are idempotent.
pub(crate) fn emit_versioned_loop_callback_deopt(ctx: &mut FnCtx<'_>) {
    let Some(context) = ctx.versioned_loop_deopt_context.clone() else {
        return;
    };
    let resume_ptr = ctx.block().gep(I64, &context, &[(I64, "2")]);
    let resume = ctx.block().load(I64, &resume_ptr);
    let unmarked = ctx.block().icmp_eq(I64, &resume, "-1");
    let mark_idx = ctx.new_cold_block("versioned_callback.deopt.mark");
    let continue_idx = ctx.new_block("versioned_callback.deopt.continue");
    let mark_label = ctx.block_label(mark_idx);
    let continue_label = ctx.block_label(continue_idx);
    ctx.block().cond_br(&unmarked, &mark_label, &continue_label);

    ctx.current_block = mark_idx;
    let counter_slot_ptr = ctx.block().gep(I64, &context, &[(I64, "0")]);
    let counter_slot_bits = ctx.block().load(I64, &counter_slot_ptr);
    let counter_slot = ctx.block().inttoptr(I64, &counter_slot_bits);
    let counter = ctx.block().load(I32, &counter_slot);
    let next = ctx.block().add(I32, &counter, "1");
    let next_i64 = ctx.block().zext(I32, &next, I64);
    ctx.block().store(I64, &next_i64, &resume_ptr);
    let bound_ptr = ctx.block().gep(I64, &context, &[(I64, "1")]);
    let bound_i64 = ctx.block().load(I64, &bound_ptr);
    let bound = ctx.block().trunc(I64, &bound_i64, I32);
    let poison = ctx.block().sub(I32, &bound, "1");
    ctx.block().store(I32, &poison, &counter_slot);
    ctx.block().br(&continue_label);
    ctx.current_block = continue_idx;
}

/// #8591: return this invocation's cached inline-arena state.
///
/// Recursive allocator bodies may seed the cache from a hidden parameter;
/// every other function lazily emits the ordinary entry accessor when its
/// first inline allocation site is lowered.
pub(crate) fn load_inline_arena_state(ctx: &mut FnCtx<'_>) -> String {
    load_inline_arena_state_impl(ctx)
}

/// Layout areas (`PERRY_EXP_LAYAREA`): `PERRY_EXP_LAYAREA=1` at compile time.
pub(crate) fn layarea_enabled() -> bool {
    layarea_mode() != 0
}

/// 0 = off, 1 = one state per layout key, 2 = every site uses state 0.
pub(crate) fn layarea_mode() -> u8 {
    static S: std::sync::OnceLock<u8> = std::sync::OnceLock::new();
    *S.get_or_init(|| match std::env::var("PERRY_EXP_LAYAREA").as_deref() {
        Ok("1") => 1,
        Ok("2") => 2,
        _ => 0,
    })
}

/// Does a cell of `size` bytes (header included) have a size
/// class whose state generated code can address? The state is a constant TLS
/// offset, so the target needs executable TLS.
pub(crate) fn pheap_class_of(target: &str, size: u64) -> Option<u8> {
    (size <= perry_abi::pheap_classes::MAX_SMALL_BYTES as u64
        && size % 8 == 0
        && agent_ptr::executable_tls(target))
    .then(|| perry_abi::pheap_classes::class_of(size as usize))
}

/// What a birth of `size` bytes adds to its bump state: the
/// cell size of its class (`PERRY_PHEAP_STATES[class]` hands out whole
/// cells), or `size` itself where the shared state is used. That state's
/// limit is 0 for ever, so its site always takes the runtime call.
pub(crate) fn arena_bump_bytes(target: &str, size: u64) -> u64 {
    match pheap_class_of(target, size) {
        Some(class) => perry_abi::pheap_classes::cell_bytes(class) as u64,
        None => size,
    }
}

/// The bump state of the size class of `size`
/// (`PERRY_PHEAP_STATES[class]`, 64 bytes each, same first three words as
/// the shared `InlineArenaState`), or `None`: the shared state. The layout
/// key of the layout areas is not used.
pub(crate) fn layout_arena_state(ctx: &mut FnCtx<'_>, _key: String, size: u64) -> Option<String> {
    let class = pheap_class_of(ctx.target_triple, size)?;
    let base = ctx.func.entry_tls_address("PERRY_PHEAP_STATES");
    Some(ctx.block().gep(
        crate::types::I8,
        &base,
        &[(I64, &(u64::from(class) * 64).to_string())],
    ))
}

/// [`load_inline_arena_state`] or the layout's own state (layout areas).
pub(crate) fn load_arena_state_for(ctx: &mut FnCtx<'_>, key: String, size: u64) -> String {
    match layout_arena_state(ctx, key, size) {
        Some(state) => state,
        None => load_inline_arena_state(ctx),
    }
}

fn load_inline_arena_state_impl(ctx: &mut FnCtx<'_>) -> String {
    if agent_ptr::executable_tls(ctx.target_triple) && ctx.arena_state_slot.is_none() {
        // ThreadHeap is established by gc_init on the main thread and every
        // worker before compiled code enters. One address per activation;
        // collections update the cursor in place and never move TLS storage.
        return ctx
            .func
            .entry_materialized_tls_address("PERRY_INLINE_ARENA_STATE");
    }
    // The state is resolved on the first allocation that actually executes,
    // not in the entry block: a function whose hot path never allocates
    // (`exists`, the typed guard arms of `set`) used to pay the thread-local
    // accessor on every call for an allocation on a cold branch. The slot is
    // an entry alloca so the resolved pointer is shared by every later site,
    // including sites inside loops; a seeded slot (#8591's hidden parameter)
    // is simply never null.
    let arena_state_slot = if let Some(slot) = ctx.arena_state_slot.clone() {
        slot
    } else {
        let slot = ctx.func.alloca_entry_null_ptr();
        ctx.arena_state_slot = Some(slot.clone());
        ctx.arena_state_lazy = true;
        slot
    };
    if !ctx.arena_state_lazy {
        // Seeded by the recursive-allocator entry: never null.
        return ctx.block().load(PTR, &arena_state_slot);
    }
    let cached = ctx.block().load(PTR, &arena_state_slot);
    let is_null = ctx.block().icmp_eq(PTR, &cached, "null");
    let init_idx = ctx.new_block("arena_state.init");
    let done_idx = ctx.new_block("arena_state.ready");
    let init_label = ctx.block_label(init_idx);
    let done_label = ctx.block_label(done_idx);
    let cached_pred = ctx.block().label.clone();
    ctx.block().cond_br(&is_null, &init_label, &done_label);

    ctx.current_block = init_idx;
    let (fresh, init_pred) = if hot_tls::inline_hot_tls_enabled(ctx) {
        // Apple aarch64: the runtime accessor is one hot-cache lookup, a
        // field load and a lazy-init test — do those here and keep the call
        // for the misses (no key, unpublished cache, uninitialised state).
        let lookup = hot_tls::emit_hot_tls_lookup(ctx, "arena_state");
        let ready_idx = ctx.new_block("arena_state.hot_tls.ready");
        let resolved_idx = ctx.new_block("arena_state.hot_tls.resolved");
        let ready_label = ctx.block_label(ready_idx);
        let resolved_label = ctx.block_label(resolved_idx);
        let slow_label = ctx.block_label(lookup.slow_idx);
        let state_ptr =
            hot_tls::hot_tls_field(ctx, &lookup.hot, hot_tls::HOT_TLS_INLINE_STATE_OFFSET);
        let state = {
            let blk = ctx.block();
            let state = blk.load(PTR, &state_ptr);
            let data = blk.load(PTR, &state);
            let data_initialised = blk.icmp_ne(PTR, &data, "null");
            let initialised = data_initialised;
            blk.cond_br(&initialised, &ready_label, &slow_label);
            state
        };
        ctx.current_block = ready_idx;
        ctx.block().store(PTR, &state, &arena_state_slot);
        let ready_pred = ctx.block().label.clone();
        ctx.block().br(&resolved_label);

        ctx.current_block = lookup.slow_idx;
        let called = ctx.block().call(PTR, "js_inline_arena_state", &[]);
        ctx.block().store(PTR, &called, &arena_state_slot);
        let slow_pred = ctx.block().label.clone();
        ctx.block().br(&resolved_label);

        ctx.current_block = resolved_idx;
        let resolved = ctx
            .block()
            .phi(PTR, &[(&state, &ready_pred), (&called, &slow_pred)]);
        (resolved, ctx.block().label.clone())
    } else {
        let fresh = ctx.block().call(PTR, "js_inline_arena_state", &[]);
        ctx.block().store(PTR, &fresh, &arena_state_slot);
        (fresh, ctx.block().label.clone())
    };
    ctx.block().br(&done_label);

    ctx.current_block = done_idx;
    ctx.block()
        .phi(PTR, &[(&cached, &cached_pred), (&fresh, &init_pred)])
}

impl<'a> FnCtx<'a> {
    /// Whether the existing i1 `proof` dominates the end of the current
    /// block, counting the body start's edge its activation adds later
    /// (`LlFunction::proof_dominates_block_end`).
    pub(crate) fn proof_dominates_here(&self, proof: &str) -> bool {
        let pending = self.agent_block.as_ref().map(|a| a.pending_edge());
        self.func
            .proof_dominates_block_end(proof, self.current_block, pending)
    }

    /// Is `e` the `this` of a STATIC class member — i.e. a receiver that holds
    /// the class CONSTRUCTOR function object rather than an instance?
    ///
    /// `receiver_class_name` answers `Some(<owning class>)` for `Expr::This`
    /// in a static body just as it does in an instance body, because both read
    /// `class_stack`. Callers that go on to treat that class name as a
    /// statement about the receiver's LAYOUT — stripping the NaN-box to an
    /// `ObjectHeader*`, indexing a packed field slot — are only entitled to do
    /// so for an instance, so they ask this first (#9369).
    ///
    /// Sees through `Expr::PrivateGuard`, which returns its receiver
    /// unchanged, mirroring `receiver_class_name`'s own arm for it.
    ///
    /// #9404 made `receiver_class_name` / `static_type_of` themselves refuse
    /// `Expr::This` in a static body, so the two call sites below are now
    /// defense in depth rather than the only guard: neither can be reached
    /// with a static `this` any more (the class name they gate on comes from
    /// `receiver_class_name`, which answers `None`, or from
    /// `guarded_declared_class_{get,store}_candidate`, which requires a
    /// `LocalGet`). They are kept because they encode the reason — a class ref
    /// has no instance layout — at the sites that would strip the NaN-box.
    pub(crate) fn is_static_class_this(&self, e: &perry_hir::Expr) -> bool {
        if !self.in_static_member {
            return false;
        }
        match e {
            perry_hir::Expr::This => true,
            perry_hir::Expr::PrivateGuard { object, .. } => self.is_static_class_this(object),
            _ => false,
        }
    }

    /// Return runtime-derived initializer evidence only when no write anywhere
    /// in this region can have invalidated it.
    ///
    /// This deliberately uses the conservative whole-region answer rather
    /// than statement order: a missed optimization is safe, while using a
    /// type after a non-dominating write is a wrong-code bug (#7846). Declared
    /// annotations are never inserted into this map, so a successful lookup is
    /// both provenance-checked and write-stable.
    /// May binding `id` keep the runtime-derived `proof`?
    ///
    /// A proof about the CONTENTS of an object (its property types) is
    /// established once, at the binding; a later `delete`, store or
    /// `defineProperty` changes a property without touching the binding. Such
    /// a proof is kept only for a binding whose object nothing writes for its
    /// whole life (`collectors::contents_stable_bindings`). A class identity
    /// claims no contents: its field reads are re-checked as declared-only.
    pub(crate) fn admits_contents_proof(&self, id: u32, proof: &HirType) -> bool {
        !self.proof_claims_contents(proof, 0) || self.contents_stable_bindings.contains(&id)
    }

    fn proof_claims_contents(&self, ty: &HirType, depth: usize) -> bool {
        if depth > 16 {
            return true;
        }
        match ty {
            HirType::Object(_) => true,
            HirType::Named(name) => {
                if let Some(alias) = self.type_aliases.get(name) {
                    self.proof_claims_contents(alias, depth + 1)
                } else {
                    self.interfaces.contains_key(name)
                }
            }
            HirType::Union(variants) | HirType::Tuple(variants) => variants
                .iter()
                .any(|v| self.proof_claims_contents(v, depth + 1)),
            HirType::Array(element) => self.proof_claims_contents(element, depth + 1),
            HirType::Generic { base, type_args } if base == "Array" => type_args
                .iter()
                .any(|v| self.proof_claims_contents(v, depth + 1)),
            _ => false,
        }
    }

    pub(crate) fn stable_local_type_proof(&self, id: &u32) -> Option<&HirType> {
        if self.reassigned_locals.contains(id) {
            self.typed_locals.get(id)
        } else {
            self.proven_local_types
                .get(id)
                .or_else(|| self.typed_locals.get(id))
        }
    }

    /// Return the binding's erased TypeScript type even if the binding is
    /// reassigned.
    ///
    /// This escape hatch is for sites whose independent representation proof
    /// or runtime guard validates the current value. Every production call is
    /// inventoried by `scripts/check/local_binding_type_audit.py`; adding one without
    /// an allowlist rationale fails CI.
    pub(crate) fn local_type_hint(&self, id: &u32) -> Option<&HirType> {
        self.local_types.get(id)
    }

    /// Snapshot a binding's runtime-derived proof so a branch-scoped narrowing
    /// can be undone EXACTLY.
    ///
    /// This is restore bookkeeping, not evidence: the value is only ever
    /// written back into `proven_local_types`, never consumed as a type fact,
    /// so it deliberately does not go through `stable_local_type_proof`. That
    /// accessor answers `None` for a reassigned binding, which as a *snapshot*
    /// would silently DROP the entry on restore instead of restoring it — a
    /// narrowing that outlives its branch, which is the wrong-code shape this
    /// module exists to prevent. Inventoried by
    /// `scripts/check/local_binding_type_audit.py` like the other two accessors.
    ///
    /// A `var` whose proofs end with a statement list has none to restore: the
    /// code in between may have ended it.
    pub(crate) fn snapshot_guarded_proof(&self, id: &u32) -> Option<HirType> {
        if self.var_proof_scopes.contains_key(id) {
            return None;
        }
        self.proven_local_types.get(id).cloned()
    }

    pub(crate) fn has_imported_extern_binding(&self, name: &str) -> bool {
        self.imported_vars.contains(name)
            || self.import_function_prefixes.contains_key(name)
            || self.import_function_v8_specifiers.contains_key(name)
    }

    /// The `Ptr<Shape>` proof for a receiver expression, if any — the single
    /// entry point every representation-selection object site consults.
    ///
    /// * `Expr::LocalGet` — Phase 3b: a shape-proven local
    ///   (`collectors/ptr_shape.rs`), proven by provenance + containment.
    /// * `Expr::This` — Phase 5a: the proven receiver of a proven-`this`
    ///   method clone (`collectors/proven_this.rs`), proven by the routing call
    ///   site's class-id + keys-token guard.
    ///
    /// Both carry the identical storage contract (a shadow-bound,
    /// tagged-at-rest NaN-boxed slot), so consumers need no case analysis:
    /// re-derive the raw pointer from the slot at every access.
    pub(crate) fn ptr_shape_receiver_fact(
        &self,
        e: &perry_hir::Expr,
    ) -> Option<&crate::collectors::PtrShapeLocal> {
        // An admitted region's authority covers its receivers' STORES only
        // (`ptr_shape_store_fact`). A read or a call's dispatch keeps the
        // route it has outside the region: it writes nothing the region's
        // facts rest on, and the region's own bare stores keep every lane's
        // representation, so the exact-class proof stays true inside it.
        if !self.repsel_context_allows_ptr_shape
            && self.repsel_ptr_shape_context_denial != Some(PTR_SHAPE_REGION_AUTHORITY)
        {
            // #7106 follow-up: this early return is the whole of mechanism 2.
            // The fact EXISTS — `collect_shape_proven_ptr_locals` already ran
            // and already recorded a `select()` for it — and every access site
            // below silently falls through to the guarded diamond. Recording
            // it is what stops a proven-and-wasted value from reading exactly
            // like a proven-and-applied one in the census.
            if crate::opt_report::enabled() {
                self.report_ptr_shape_context_drop(e);
            }
            return None;
        }
        match e {
            perry_hir::Expr::LocalGet(id) => self.ptr_shape_local_fact(*id),
            perry_hir::Expr::This => self.proven_this.as_ref(),
            _ => None,
        }
    }

    /// Object model step 3: the one class `e` is EXACTLY an instance of, when
    /// its family set is proven: a `Ptr<Shape>` local or proven `this`, or a
    /// `const` binding constructed by `new C(…)`
    /// (`spec_abi_sites::single_binding_families`).
    pub(crate) fn exact_receiver_class(&self, e: &perry_hir::Expr) -> Option<String> {
        match e {
            perry_hir::Expr::LocalGet(id) => self
                .native_facts
                .shape_stability
                .exact_class_bindings
                .get(id)
                .cloned(),
            _ => None,
        }
    }

    /// Object model step 3: the binding id of the one prototype holder `e`'s
    /// family is created with (`const o = Object.create(P)`).
    pub(crate) fn known_holder_binding(&self, e: &perry_hir::Expr) -> Option<u32> {
        match e {
            perry_hir::Expr::LocalGet(id) => self
                .native_facts
                .shape_stability
                .ocreate_holder_bindings
                .get(id)
                .copied(),
            _ => None,
        }
    }

    /// The `Ptr<Shape>` proof a STORE to `e` may act on.
    ///
    /// An admitted loop/body region owns its receivers' stores
    /// ([`PTR_SHAPE_REGION_AUTHORITY`]): its live ShapeId guard and store
    /// admission replace the unguarded store route, so inside the region a
    /// store never takes it. Reads and a call's dispatch are not under that
    /// authority ([`FnCtx::ptr_shape_receiver_fact`]).
    pub(crate) fn ptr_shape_store_fact(
        &self,
        e: &perry_hir::Expr,
    ) -> Option<&crate::collectors::PtrShapeLocal> {
        if !self.repsel_context_allows_ptr_shape {
            if crate::opt_report::enabled() {
                self.report_ptr_shape_context_drop(e);
            }
            return None;
        }
        self.ptr_shape_receiver_fact(e)
    }

    /// Shared exact-shape lookup for a local, with clone-parameter overlays
    /// taking precedence over ordinary native facts.
    fn ptr_shape_local_fact(&self, id: u32) -> Option<&crate::collectors::PtrShapeLocal> {
        self.proven_shape_params
            .get(&id)
            .or_else(|| self.native_facts.shape_proven_ptr_local(id))
    }

    /// Caller-side containment proof used to admit an argument-shape clone
    /// route, paired with whether that route must still emit its runtime
    /// class+ShapeId guard.
    ///
    /// This deliberately ignores the raw-pointer representation context gate:
    /// the caller keeps a tagged value, the route rechecks its live class and
    /// shape, and the clone binds its own tagged shadow slot. Only the proof
    /// that no external alias can reshape the argument is consumed here.
    ///
    /// The guard may be elided in exactly one case: the caller already holds
    /// the BROAD `Ptr<Shape>` representation fact, which by construction was
    /// proven in a barrier-free module (rule 5) with full containment (rules
    /// 1-4). There the caller is itself licensed to read this object's
    /// declared fields at fixed offsets without a guard, so the clone's reads
    /// add no exposure and the guard is tautological.
    ///
    /// The route-only fact is weaker — it is collected with rule 5's
    /// module-wide barrier kill BYPASSED — so it must never license guard-free
    /// field access, and its route keeps the guard plus the generic fallback.
    pub(crate) fn ptr_shape_argument_route_fact(
        &self,
        e: &perry_hir::Expr,
    ) -> Option<(&crate::collectors::PtrShapeLocal, bool)> {
        match e {
            // Ordinary native facts are containment proofs. A selected clone
            // parameter inherits the class fact from its caller's guard, but
            // forwarded clone parameters retain an explicit guard/fallback at
            // the next route because their fact originates at a dynamic
            // caller boundary.
            perry_hir::Expr::LocalGet(id) => self
                .proven_shape_params
                .get(id)
                .map(|fact| (fact, true))
                .or_else(|| {
                    self.native_facts
                        .shape_proven_ptr_local(*id)
                        .map(|fact| (fact, false))
                })
                .or_else(|| {
                    self.native_facts
                        .guarded_argument_route_local(*id)
                        .map(|fact| (fact, true))
                }),
            // `proven_this` may come from a runtime receiver guard rather than
            // containment, so it cannot justify an argument clone route.
            _ => None,
        }
    }

    /// The `Ptr<Shape>` fact for `e` ignoring the context gate — the proof the
    /// analysis actually produced, as opposed to permission for an unguarded
    /// access. Used for reporting and for class provenance in a separately
    /// shape-guarded region; never grants native-slot or numeric permission.
    /// The `Ptr<Shape>` class of a local whatever the lowering context
    /// (planning a region decides before the context is set).
    pub(crate) fn ptr_shape_class_of_local(&self, id: u32) -> Option<&str> {
        self.ptr_shape_local_fact(id).map(|f| f.class_name.as_str())
    }

    fn ptr_shape_fact_ignoring_context(
        &self,
        e: &perry_hir::Expr,
    ) -> Option<&crate::collectors::PtrShapeLocal> {
        match e {
            perry_hir::Expr::LocalGet(id) => self.ptr_shape_local_fact(*id),
            perry_hir::Expr::This => self.proven_this.as_ref(),
            _ => None,
        }
    }

    /// Class provenance for a region's static supplier, never a license for
    /// raw access. The supplier must validate the live ShapeId and obtain all
    /// offsets/representations from that shape. Unlike the unguarded accessor,
    /// this route is valid while region lowering owns representation authority.
    /// Other unguarded-context denials do not invalidate a class hint either:
    /// region eligibility still rejects unsupported bindings, and its guarded
    /// loads re-read tagged roots. No native-slot permission is inherited here.
    /// The collection OFF knob removes the fact itself; this accessor cannot
    /// recreate it from a type annotation.
    pub(crate) fn ptr_shape_region_class(&self, e: &perry_hir::Expr) -> Option<String> {
        self.ptr_shape_fact_ignoring_context(e)
            .map(|fact| fact.class_name.clone())
    }

    /// Record that a selected `Ptr<Shape>` proof was dropped by the context
    /// gate (`repsel_context_allows_ptr_shape == false`).
    ///
    /// Deliberately silent when the context permits the representation and only
    /// the `PERRY_CANONICAL_I32_LOCALS` bisection knob turned it off: that arm
    /// must produce the default build's entries minus the selections, never a
    /// class of entry the default build cannot emit (same rule as
    /// `slot_rep::body_context_denial`).
    fn report_ptr_shape_context_drop(&self, e: &perry_hir::Expr) {
        let Some(rule) = self.repsel_ptr_shape_context_denial else {
            return;
        };
        let Some(fact) = self.ptr_shape_fact_ignoring_context(e) else {
            return;
        };
        let (position, fallback) = match e {
            perry_hir::Expr::This => (crate::opt_report::Position::Param, "this"),
            _ => (crate::opt_report::Position::Local, "<local>"),
        };
        let local_id = match e {
            perry_hir::Expr::LocalGet(id) => Some(*id),
            _ => None,
        };
        let name = fact.report_name.as_deref().unwrap_or(fallback);
        let (reason, issue) = crate::expr::ptr_shape_context_rule_text(rule);
        crate::opt_report::unconsumed(crate::opt_report::Unconsumed {
            position,
            name,
            local_id,
            analysis: crate::opt_report::Analysis::PtrShape,
            rep: "Ptr<Shape>",
            rule,
            reason,
            tier: crate::opt_report::Tier::CompilerLimitation,
            issue: Some(issue),
            detail: Some(format!(
                "proven Ptr<Shape> of class {}; this access cannot use the unguarded receiver route",
                fact.class_name
            )),
        });
    }

    /// Record that codegen COMMITTED to a `Ptr<Shape>` lowering for `e`.
    ///
    /// Call from the taken branch of a site that has already decided to emit
    /// the guard-free form, or from an emitted region access whose static
    /// supplier was selected using this fact's class provenance. The region's
    /// ShapeId guard still owns its slot/representation authority. Never call
    /// from the accessor, which answers `Some` at
    /// sites that then reject the fact on a class or numeric-field mismatch and
    /// emit the guarded diamond anyway.
    pub(crate) fn note_ptr_shape_consumed(&self, e: &perry_hir::Expr, site: &'static str) {
        if !crate::opt_report::enabled() {
            return;
        }
        let Some(fact) = self.ptr_shape_fact_ignoring_context(e) else {
            return;
        };
        let (position, fallback) = match e {
            perry_hir::Expr::This => (crate::opt_report::Position::Param, "this"),
            _ => (crate::opt_report::Position::Local, "<local>"),
        };
        let local_id = match e {
            perry_hir::Expr::LocalGet(id) => Some(*id),
            _ => None,
        };
        crate::opt_report::consume(
            position,
            fact.report_name.as_deref().unwrap_or(fallback),
            local_id,
            crate::opt_report::Analysis::PtrShape,
            "Ptr<Shape>",
            site,
        );
    }

    pub fn next_loop_proof_scope_id(&mut self) -> u32 {
        let id = self.next_loop_proof_scope_id;
        self.next_loop_proof_scope_id = self
            .next_loop_proof_scope_id
            .checked_add(1)
            .expect("loop proof scope id overflow");
        id
    }

    /// Where emission stands: blocks, current block, instructions in it
    /// ([`crate::try_lower`]).
    #[cfg(debug_assertions)]
    pub(crate) fn emission_mark(&mut self) -> (usize, usize, usize) {
        let insts = self
            .func
            .block_mut(self.current_block)
            .map_or(0, |block| block.instruction_count());
        (self.func.num_blocks(), self.current_block, insts)
    }

    /// A try-lowerer answered `Ok(None)`: it must not have emitted anything
    /// since `mark` ([`crate::try_lower`]).
    #[cfg(debug_assertions)]
    pub(crate) fn assert_nothing_emitted(&mut self, mark: (usize, usize, usize), lowerer: &str) {
        let now = self.emission_mark();
        debug_assert!(
            now == mark,
            "`{lowerer}` returned Ok(None) after emitting code in `{}` \
             (blocks, current block, instructions: {mark:?} -> {now:?}); \
             the generic lowering evaluates the expression again",
            self.func.name,
        );
    }

    pub fn block(&mut self) -> &mut LlBlock {
        crate::fallback_diag::set_symbol(&self.func.name);
        self.func
            .block_mut(self.current_block)
            .expect("current_block index points at a valid block")
    }

    /// Create a new block and return its index, **without** switching the
    /// current_block pointer. The caller is responsible for deciding when
    /// to flip.
    pub fn new_block(&mut self, name: &str) -> usize {
        let _ = self.func.create_block(name);
        self.func.num_blocks() - 1
    }

    /// [`Self::new_block`] for a slow arm this emitter creates itself: a guard
    /// miss, a generic fallback, a cold or deopt path. A conditional branch
    /// into it from a non-cold block carries `!prof` weights marking it
    /// unlikely ([`crate::inst::COLD_ARM_WEIGHTS`]).
    pub fn new_cold_block(&mut self, name: &str) -> usize {
        let _ = self.func.create_cold_block(name);
        self.func.num_blocks() - 1
    }

    /// Label of a block by index — needed when emitting a branch.
    pub fn block_label(&self, idx: usize) -> String {
        self.func
            .blocks()
            .get(idx)
            .map(|b| b.label.clone())
            .expect("valid block index")
    }

    fn typed_feedback_site_id(&self, local_site_id: u32) -> u64 {
        let mut h = 0x811c9dc5u32;
        for b in self.strings.module_prefix().bytes() {
            h ^= b as u32;
            h = h.wrapping_mul(0x0100_0193);
        }
        (((h & 0x7fff_ffff) as u64) << 32) | local_site_id as u64
    }

    pub fn current_block_label(&self) -> String {
        self.block_label(self.current_block)
    }

    pub fn region_id_for_label(&self, label: &str) -> String {
        format!(
            "{}.{}.{}",
            self.module_slug,
            self.source_function_slug,
            native_region_slug(label)
        )
    }
}

// Issue #1098 phase 2: lower_expr arm-bodies extracted into
// per-chunk sibling modules. The dispatch in `lower_expr` below routes each
// variant to its module's `lower(ctx, expr)` helper.
mod array_append;
mod array_methods;
pub(crate) mod array_pop;
mod array_push;
mod array_push_own;
mod arrays_finds;
pub(crate) mod bigint64;
mod bigint_set;
mod binary;
#[cfg(test)]
mod boolean_number_tests;
pub(crate) mod call_spread;
pub(crate) mod calls;
mod child_proc;
pub(crate) mod class_env;
pub(crate) mod class_field_push;
pub(crate) mod class_first_evaluation;
mod closure;
#[cfg(test)]
mod sort_numeric_codegen_tests;
pub(crate) use closure::{plain_async_step_release_ids, push_capture_word};
mod compare;
pub(crate) use compare::ordinary_object_allocation;
pub(crate) mod region_guard;
pub(crate) use compare::lower_string_literal_strict_eq;
#[cfg(test)]
mod compare_tests;
mod conditional;
mod dyn_extern_i18n;
#[cfg(test)]
mod dynamic_add_tree_tests;
mod env_clones;
mod fs_await;
#[cfg(test)]
mod hit_path_tests;
pub(crate) mod index_get;
pub(crate) use index_get::guarded_array::{
    emit_dense_prefix_elements, emit_spread_stack_admission,
};
mod await_site;
pub(crate) mod booleans;
#[cfg(test)]
mod const_read_binding_tests;
pub(crate) mod exact_local;
pub(crate) mod fixed_owner;
pub(crate) mod heal_holder;
pub(crate) mod held_extent;
pub(crate) mod held_len;
#[cfg(test)]
mod index_get_claim_tests;
pub(crate) mod index_key;
pub(crate) mod int32_key;
pub(crate) mod int32_operand;
pub(crate) mod int32_shadow;
pub(crate) mod int64_local;
pub(crate) mod int_or_miss;
pub(crate) mod int_product;
pub(crate) mod int_twin;
#[cfg(test)]
mod kind_entry_selection_tests;
pub(crate) mod literal_strings;
#[cfg(test)]
mod map_entry_fusion_tests;
pub(crate) mod masked_window;
#[cfg(test)]
mod null_default_numeric_add_tests;
pub(crate) mod number_shadow;
#[cfg(test)]
mod packed_loop_sum_tests;
pub(crate) mod string_length;
pub(crate) mod string_window;
pub(crate) mod suffix_cursor;

#[cfg(test)]
mod bigint_bitwise_tests;
#[cfg(test)]
mod bitwise_i32_merge_tests;
pub(crate) mod byte_cell;
pub(crate) mod class_guard_memo;
pub(crate) mod map_entry_fusion;
#[cfg(test)]
mod neg_clz_coerce_tests;
pub(crate) mod oob_nan;
mod ptr_numarray_access;
pub(crate) mod ta_element_read;
pub(crate) mod ta_hold;
mod ta_param_f64_read;
pub(crate) mod ta_resolve;
mod toint32;
#[cfg(test)]
mod toint32_tests;
pub(crate) mod typed_element;
pub(crate) mod u8_arith;
pub(crate) mod u8_buffer_read;
#[cfg(test)]
mod unary_bigint_tests;
#[cfg(test)]
mod unary_bitnot_tests;
pub(crate) use index_get::{
    affine_counter_occurrences, affine_index_fits_i64, emit_affine_index_i64_with,
    lower_live_element, lower_live_index, lower_record_index, lower_record_next,
    numeric_index_has_integer_array_index_proof, packed_f64_loop_index_parts,
};
pub(crate) use masked_window::masked_window_fact_for_index;
pub(crate) mod builtin_write_guard;
/// Rooting coverage for the computed-store arms the TS corpora cannot reach
/// (#7637, #7638, #7639) — see the module header for why they cannot.
#[cfg(test)]
mod computed_store_rooting_tests;
mod index_set;
mod index_set_guarded;
mod index_set_head;
mod index_set_packed_loop;
mod index_set_rep;
mod index_set_typed_array;
mod instance_misc1;
pub(crate) mod member_base;
mod member_update;
pub(crate) mod proto_key_guard;
mod typed_array_rmw;
mod typed_array_update;
pub(crate) use instance_misc1::builtin_parent_reserved_class_id;
pub(crate) mod class_family_read;
pub(crate) mod class_field_inline_guard;
pub(crate) mod element_shape_guard;
pub(crate) mod element_shape_reads;
mod generator_control_slots;
pub(crate) mod ic_fast_split;
mod js_runtime;
mod literals_vars;
pub(crate) mod private_resume_frame;
pub(crate) mod resume_locals;
pub(crate) use literals_vars::{
    bind_local, bind_lowered_value_to_local, demote_extracted_string_binding,
    note_born_local_write, operand_keeps_string, receiver_free_string_method,
    string_read_marks_held, with_character_read, with_non_escaping_import, with_non_escaping_read,
};
pub(crate) mod logical_collections;
mod math_simple;
pub(crate) mod method_site;
mod misc_methods;
mod named_accessor;
pub(crate) mod new_dynamic;
pub(crate) mod number_to_string_inline;
#[cfg(test)]
mod number_to_string_inline_tests;
mod objects_arrays_lit;
pub(crate) mod os_uri_dates;
pub(crate) mod private_field_site;
pub(crate) mod property_get;
pub(crate) mod property_set;
pub(crate) mod short_string;
pub(crate) use named_accessor::contained_number_get;
pub(crate) mod checked_super;
pub(crate) mod instance_capture;
pub(crate) mod proxy_reflect;
pub(crate) mod put_value_store_ic;
pub(crate) mod receiver_range;
mod static_field_meta;
pub(crate) mod static_method;
pub(crate) mod store_census;
mod string_regex_proc;
pub(crate) mod super_constructor;
pub(crate) mod super_method;
#[cfg(test)]
mod super_property_set_order_tests;
pub(crate) mod this_super_call;
pub(crate) use perry_hir::is_other_builtin_constructor_name;
mod unary;
mod url_main;

fn collection_fact(
    receiver_kind: &str,
    fact_suffix: &str,
    state: &str,
) -> crate::native_value::NativeFactUse {
    crate::native_value::NativeFactUse {
        fact_id: format!("{receiver_kind}.{fact_suffix}"),
        kind: "type_fact".to_string(),
        local_id: None,
        state: state.to_string(),
        detail: fact_suffix.to_string(),
        reason: None,
    }
}

pub(crate) fn record_collection_string_key_selected(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    key_handle: &str,
    receiver_kind: &'static str,
    helper: &'static str,
) {
    let lowered = LoweredValue::string_ref(key_handle);
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        &lowered,
        None,
        None,
        None,
        None,
        None,
        None,
        vec![collection_fact(
            receiver_kind,
            "string_key_helper",
            "consumed",
        )],
        Vec::new(),
        false,
        false,
        vec![
            format!("selected_helper={helper}"),
            "key_rep=string_ref".to_string(),
            "boxed_key_avoided=true".to_string(),
        ],
    );
}

pub(crate) fn record_collection_string_key_value_selected(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    lowered_value: &LoweredValue,
    receiver_kind: &'static str,
    value_fact_suffix: &'static str,
    helper: &'static str,
) {
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        lowered_value,
        None,
        None,
        None,
        None,
        None,
        None,
        vec![
            collection_fact(receiver_kind, "string_key_helper", "consumed"),
            collection_fact(receiver_kind, value_fact_suffix, "consumed"),
        ],
        Vec::new(),
        false,
        false,
        vec![
            format!("selected_helper={helper}"),
            "key_rep=string_ref".to_string(),
            format!("value_rep={}", lowered_value.rep.name()),
            "boxed_key_avoided=true".to_string(),
            "boxed_value_avoided_until_map_slot=true".to_string(),
        ],
    );
}

pub(crate) fn record_collection_string_key_fallback(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    key_box: &str,
    receiver_kind: &'static str,
    helper: &'static str,
    reason: &'static str,
) {
    let lowered = LoweredValue::js_value(key_box);
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        &lowered,
        None,
        None,
        None,
        None,
        None,
        None,
        Vec::new(),
        vec![collection_fact(
            receiver_kind,
            "string_key_helper",
            "rejected",
        )],
        false,
        false,
        vec![
            format!("generic_helper={helper}"),
            format!("typed_collection_rejected={reason}"),
            "key_rep=js_value".to_string(),
        ],
    );
}

pub(crate) fn record_collection_number_key_selected(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    key_raw: &str,
    receiver_kind: &'static str,
    fact_suffix: &'static str,
    helper: &'static str,
    key_label: &'static str,
) {
    let lowered = LoweredValue::f64(key_raw.to_string());
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        &lowered,
        None,
        None,
        None,
        None,
        None,
        None,
        vec![collection_fact(receiver_kind, fact_suffix, "consumed")],
        Vec::new(),
        false,
        false,
        vec![
            format!("selected_helper={helper}"),
            format!("{key_label}_rep=raw_f64"),
            format!("{key_label}_guard=js_typed_f64_arg_guard"),
            "generic_helper_avoided=true".to_string(),
        ],
    );
}

pub(crate) fn record_collection_number_key_fallback(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    key_box: &str,
    receiver_kind: &'static str,
    fact_suffix: &'static str,
    helper: &'static str,
    reason: &'static str,
    key_label: &'static str,
) {
    let lowered = LoweredValue::js_value(key_box);
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        &lowered,
        None,
        None,
        None,
        None,
        None,
        None,
        Vec::new(),
        vec![collection_fact(receiver_kind, fact_suffix, "rejected")],
        false,
        false,
        vec![
            format!("generic_helper={helper}"),
            format!("typed_collection_rejected={reason}"),
            format!("{key_label}_rep=js_value"),
        ],
    );
}

pub(crate) fn record_collection_typed_value_selected(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    lowered_value: &LoweredValue,
    receiver_kind: &'static str,
    fact_suffix: &'static str,
    helper: &'static str,
    slot_boundary: &'static str,
) {
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        lowered_value,
        None,
        None,
        None,
        None,
        None,
        None,
        vec![collection_fact(receiver_kind, fact_suffix, "consumed")],
        Vec::new(),
        false,
        false,
        vec![
            format!("selected_helper={helper}"),
            format!("value_rep={}", lowered_value.rep.name()),
            format!("boxed_value_avoided_until_{slot_boundary}=true"),
        ],
    );
}

pub(crate) fn record_collection_typed_value_fallback(
    ctx: &mut FnCtx<'_>,
    expr_kind: &'static str,
    consumer: &'static str,
    value_box: &str,
    receiver_kind: &'static str,
    fact_suffix: &'static str,
    helper: &'static str,
    reason: &'static str,
) {
    let lowered = LoweredValue::js_value(value_box);
    ctx.record_lowered_value_with_access_mode_and_facts(
        expr_kind,
        None,
        consumer,
        &lowered,
        None,
        None,
        None,
        None,
        None,
        None,
        Vec::new(),
        vec![collection_fact(receiver_kind, fact_suffix, "rejected")],
        false,
        false,
        vec![
            format!("generic_helper={helper}"),
            format!("typed_collection_rejected={reason}"),
            "value_rep=js_value".to_string(),
        ],
    );
}

fn is_plain_f64_local(ctx: &FnCtx<'_>, id: u32) -> bool {
    !ctx.closure_captures.contains_key(&id)
        && !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && !ctx.i32_counter_slots.contains_key(&id)
        && ctx.locals.contains_key(&id)
        && matches!(
            ctx.stable_local_type_proof(&id),
            Some(HirType::Number | HirType::Int32)
        )
}

fn is_plain_i1_local(ctx: &FnCtx<'_>, id: u32) -> bool {
    !ctx.closure_captures.contains_key(&id)
        && !ctx.boxed_vars.contains(&id)
        && !ctx.module_globals.contains_key(&id)
        && ctx.i1_local_slots.contains_key(&id)
        && matches!(ctx.stable_local_type_proof(&id), Some(HirType::Boolean))
}

/// Whether `expr` has an existing raw-`i1` proof strong enough to apply
/// JavaScript's Boolean-to-Number conversion without inspecting a boxed
/// `JSValue` at runtime.
///
/// A declared `boolean` is deliberately not enough: TypeScript annotations do
/// not constrain values that arrive through `any`. The local arm therefore
/// requires the representation-first `i1` shadow, which is removed as soon as
/// a write cannot itself be lowered to `i1`.
pub(crate) fn can_lower_proven_boolean_to_number(ctx: &FnCtx<'_>, expr: &Expr) -> bool {
    match expr {
        Expr::Bool(_) => true,
        Expr::LocalGet(id) => {
            is_plain_i1_local(ctx, *id) || is_compiler_private_async_i1_control_local(ctx, *id)
        }
        _ => false,
    }
}

/// Apply `ToNumber` to a guard-proven Boolean as the native `i1 -> f64`
/// conversion. This keeps arithmetic and relational consumers out of both the
/// NaN-box round trip and `js_number_coerce` / `js_rel_*`.
pub(crate) fn try_lower_proven_boolean_to_number(
    ctx: &mut FnCtx<'_>,
    expr: &Expr,
) -> Result<Option<String>> {
    if !can_lower_proven_boolean_to_number(ctx, expr) {
        return Ok(None);
    }
    let Some(boolean) = lower_expr_value(ctx, expr)? else {
        anyhow::bail!("proven native boolean did not lower to a native value");
    };
    if !matches!(boolean.rep, NativeRep::I1) {
        anyhow::bail!(
            "proven native boolean lowered as {}, expected i1",
            boolean.rep.name()
        );
    }

    let value = ctx.block().uitofp(I1, &boolean.value, DOUBLE);
    let lowered = LoweredValue::f64(value.clone());
    let local_id = match expr {
        Expr::LocalGet(id) => Some(*id),
        _ => None,
    };
    ctx.record_lowered_value(
        "BooleanToNumber",
        local_id,
        "ordinary_expr_value.boolean_to_number_f64",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        vec![
            "proof=native_i1".to_string(),
            "conversion=uitofp".to_string(),
        ],
    );
    Ok(Some(value))
}

pub(crate) fn is_compiler_private_async_i32_control_local(ctx: &FnCtx<'_>, id: u32) -> bool {
    (ctx.boxed_vars.contains(&id) || generator_control_slots::is_fixed(ctx, id))
        && ctx.compiler_private_async_i32_control_locals.contains(&id)
}

pub(crate) fn is_compiler_private_async_i1_control_local(ctx: &FnCtx<'_>, id: u32) -> bool {
    (ctx.boxed_vars.contains(&id) || generator_control_slots::is_fixed(ctx, id))
        && ctx.compiler_private_async_i1_control_locals.contains(&id)
}

pub(crate) fn load_boxed_local_pointer(ctx: &mut FnCtx<'_>, id: u32) -> Result<Option<String>> {
    // R-INT-CELL: an int cell's address is never handed out. Its word is not
    // a JS value, so a `js_box_get/set` caller would read or write garbage.
    if crate::scope_env::int_cell::is_int_cell(ctx, id) {
        anyhow::bail!(
            "R-INT-CELL: raw cell pointer requested for int cell {id} in {}",
            ctx.func.name
        );
    }
    if generator_control_slots::is_fixed(ctx, id) {
        return generator_control_slots::address(ctx, id).map(Some);
    }
    // A scoped binding's cell is its slot inside the scope object.
    if let Some((slot, base)) = crate::scope_env::access::load_base(ctx, id)? {
        return Ok(Some(crate::scope_env::access::cell_addr(ctx, slot, &base)));
    }
    if let Some(&capture_idx) = ctx.closure_captures.get(&id) {
        let closure_ptr = current_closure_ptr_value(ctx, "boxed local capture")?;
        let cap_bits = ctx.block().call(
            I64,
            "js_closure_get_capture_bits",
            &[(I64, &closure_ptr), (I32, &capture_idx.to_string())],
        );
        let cell = ctx
            .block()
            .and(I64, &cap_bits, crate::nanbox::POINTER_MASK_I64);
        return Ok(Some(cell));
    }
    if let Some(slot) = ctx.locals.get(&id).cloned() {
        return Ok(Some(ctx.block().load(I64, &slot)));
    }
    Ok(None)
}

/// Load a compiler-private async i32 control cell directly.
///
/// These cells are allocated by `Stmt::PreallocateBoxes` before the generated
/// state-machine closures are created. Unlike a general user capture, the
/// pointer is therefore compiler-minted and its pointee representation is
/// proven: the `I32Box` value is the first (and only) field. Keep ordinary
/// boxes on the checked runtime path; this helper is deliberately reachable
/// only from the `is_compiler_private_async_i32_control_local` arms below.
pub(crate) fn load_async_i32_control_cell(ctx: &mut FnCtx<'_>, cell: &str) -> String {
    let ptr = ctx.block().inttoptr(I64, cell);
    ctx.block().load(I32, &ptr)
}

/// Store a compiler-private async i32 control cell directly. See
/// `load_async_i32_control_cell` for the allocation/provenance proof.
pub(crate) fn store_async_i32_control_cell(ctx: &mut FnCtx<'_>, cell: &str, value: &str) {
    let ptr = ctx.block().inttoptr(I64, cell);
    ctx.block().store(I32, value, &ptr);
}

/// Load a compiler-private async boolean control cell directly. `BoolBox`'s
/// value is a Rust `bool`, represented as LLVM i1 at the FFI boundary.
pub(crate) fn load_async_i1_control_cell(ctx: &mut FnCtx<'_>, cell: &str) -> String {
    let ptr = ctx.block().inttoptr(I64, cell);
    ctx.block().load(I1, &ptr)
}

/// Store a compiler-private async boolean control cell directly. See
/// `load_async_i1_control_cell` for the representation proof.
pub(crate) fn store_async_i1_control_cell(ctx: &mut FnCtx<'_>, cell: &str, value: &str) {
    let ptr = ctx.block().inttoptr(I64, cell);
    ctx.block().store(I1, value, &ptr);
}

pub(crate) fn box_i1_for_compat_shadow(ctx: &mut FnCtx<'_>, value: &str) -> String {
    let bits = ctx.block().select(
        I1,
        value,
        I64,
        crate::nanbox::TAG_TRUE_I64,
        crate::nanbox::TAG_FALSE_I64,
    );
    ctx.block().bitcast_i64_to_double(&bits)
}

fn i32_constant_expr(expr: &Expr) -> Option<i32> {
    match expr {
        Expr::Integer(value) => i32::try_from(*value).ok(),
        Expr::Number(value) if value.is_finite() && value.fract() == 0.0 => {
            let int = *value as i64;
            i32::try_from(int).ok().filter(|_| *value == int as f64)
        }
        _ => None,
    }
}

pub(crate) fn lower_i32_control_store_value(ctx: &mut FnCtx<'_>, value: &Expr) -> Result<String> {
    if let Some(value) = i32_constant_expr(value) {
        return Ok(value.to_string());
    }
    if let Some(lowered) = lower_expr_value(ctx, value)? {
        return match lowered.rep {
            NativeRep::I32 => Ok(lowered.value),
            NativeRep::U32 => Ok(lowered.value),
            NativeRep::F64 => Ok(ctx.block().fptosi(DOUBLE, &lowered.value, I32)),
            _ => {
                let boxed = materialize_js_value(ctx, lowered, MaterializationReason::RuntimeApi);
                let number = ctx
                    .block()
                    .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &boxed)]);
                Ok(ctx.block().fptosi(DOUBLE, &number, I32))
            }
        };
    }
    let boxed = lower_expr(ctx, value)?;
    let number = ctx
        .block()
        .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &boxed)]);
    Ok(ctx.block().fptosi(DOUBLE, &number, I32))
}

pub(crate) fn lower_i1_control_store_value(ctx: &mut FnCtx<'_>, value: &Expr) -> Result<String> {
    let (_boxed, truthy) = crate::lower_conditional::lower_expr_with_truthy(ctx, value)?;
    Ok(truthy)
}

fn lower_async_i32_control_const_compare(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
) -> Result<Option<LoweredValue>> {
    // R-INT-CELL: an int cell against an int32 literal is the same `icmp`.
    let i32_cell = |ctx: &FnCtx<'_>, id: u32| {
        is_compiler_private_async_i32_control_local(ctx, id)
            || crate::scope_env::int_cell::is_int_cell(ctx, id)
    };
    let (id, constant, local_on_left) = match (left, right) {
        (Expr::LocalGet(id), other) if i32_cell(ctx, *id) => {
            let Some(constant) = i32_constant_expr(other) else {
                return Ok(None);
            };
            (*id, constant, true)
        }
        (other, Expr::LocalGet(id)) if i32_cell(ctx, *id) => {
            let Some(constant) = i32_constant_expr(other) else {
                return Ok(None);
            };
            (*id, constant, false)
        }
        _ => return Ok(None),
    };
    let value = if crate::scope_env::int_cell::is_int_cell(ctx, id) {
        crate::scope_env::int_cell::load_i32(ctx, id)?
    } else {
        let Some(ptr) = load_boxed_local_pointer(ctx, id)? else {
            return Ok(None);
        };
        generator_control_slots::load_i32(ctx, id, &ptr)
    };
    let constant_s = constant.to_string();
    let (lhs, rhs) = if local_on_left {
        (value.as_str(), constant_s.as_str())
    } else {
        (constant_s.as_str(), value.as_str())
    };
    let bit = match op {
        CompareOp::Eq | CompareOp::LooseEq => ctx.block().icmp_eq(I32, lhs, rhs),
        CompareOp::Ne | CompareOp::LooseNe => ctx.block().icmp_ne(I32, lhs, rhs),
        CompareOp::Lt => ctx.block().icmp_slt(I32, lhs, rhs),
        CompareOp::Le => ctx.block().icmp_sle(I32, lhs, rhs),
        CompareOp::Gt => ctx.block().icmp_sgt(I32, lhs, rhs),
        CompareOp::Ge => ctx.block().icmp_sge(I32, lhs, rhs),
    };
    let lowered = LoweredValue::i1(bit);
    ctx.record_lowered_value(
        "Compare",
        Some(id),
        "compiler_private_async_control.i32_compare",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        vec![format!("constant={constant}")],
    );
    Ok(Some(lowered))
}

/// `left <op> right` for `+ - * /` on two proven Numbers as a native f64.
///
/// The shape of every operator lowerer here: a pure gate (it borrows `ctx`
/// shared, so it cannot emit), then the left operand's own try (`None` from
/// it emits nothing), then a finish that cannot answer `None`. Once the left
/// operand is emitted the operator is finished here: a `None` would make the
/// generic lowering evaluate the left operand again (#16715).
fn lower_numeric_binary_value(
    ctx: &mut FnCtx<'_>,
    op: BinaryOp,
    left: &Expr,
    right: &Expr,
) -> Result<Option<LoweredValue>> {
    if !numeric_binary_has_native_form(ctx, op, left, right) {
        return Ok(None);
    }
    let Some(lowered) = crate::try_lower!(ctx, lower_numeric_operand_value(ctx, left))? else {
        return Ok(None);
    };
    finish_numeric_binary(ctx, op, left, lowered, right).map(Some)
}

/// The static half of [`lower_numeric_binary_value`]: whether `left <op>
/// right` takes the native f64 form at all.
fn numeric_binary_has_native_form(
    ctx: &FnCtx<'_>,
    op: BinaryOp,
    left: &Expr,
    right: &Expr,
) -> bool {
    if !matches!(
        op,
        BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul | BinaryOp::Div | BinaryOp::Mod
    ) {
        return false;
    }
    if !is_numeric_expr(ctx, left) || !is_numeric_expr(ctx, right) {
        return false;
    }

    // #7773: `is_numeric_expr` answering `true` is not always a PROOF — for a
    // class-field read, an array element, or a local refined from one, it is
    // just the declared type repeated back, and nothing enforces declared types
    // at runtime. This tier emits a bare `fadd`/`fmul` with no residual coerce
    // at all, and arithmetic on a NaN-BOXED value propagates the payload
    // instead of producing NaN — so a string laundered into a `x: number` slot
    // came back out of `v * 2` still a string (`typeof` said `"string"`).
    //
    // Hand those to `binary::lower`, which has both remedies: the runtime tag
    // test that keeps `+` on the spec's string-concat dispatch, and the
    // residual `js_number_coerce` that gives every other operator its
    // `ToNumber`. Same hand-off shape as the two Mod cases below, and for the
    // same reason — it must run before operand lowering so an `Ok(None)` emits
    // no dead loads or duplicate records.
    if crate::type_analysis::numeric_proof_is_declared_only(ctx, left)
        || crate::type_analysis::numeric_proof_is_declared_only(ctx, right)
    {
        return false;
    }
    // R-OOB-NAN: a byte read not proven in bounds is a Number or `undefined`,
    // so its JS value is no f64 (`2 + u8[7]` printed `undefined`).
    // `binary::lower` reads it in number context: NaN out of bounds.
    let unbounded_byte = |e: &Expr| {
        matches!(e, Expr::Uint8ArrayGet { .. } | Expr::BufferIndexGet { .. })
            && !ta_element_read::byte_read_is_in_bounds(ctx, e)
    };
    if unbounded_byte(left) || unbounded_byte(right) {
        return false;
    }

    // `binary::lower` owns both remainder specializations: the static integer
    // proof and the runtime-checked i32 path with an `frem` fallback. Keep all
    // numeric `%` expressions on that one path so native-value lowering cannot
    // bypass the guard and retain an unconditional libm call.
    !matches!(op, BinaryOp::Mod)
}

/// The rest of [`lower_numeric_binary_value`] once `left` is emitted: it
/// always produces the value. Both operands are proven Numbers (not
/// declared-only, [`numeric_binary_has_native_form`]), so a JS value of
/// either is its f64, or `undefined` for an element read past the end.
fn finish_numeric_binary(
    ctx: &mut FnCtx<'_>,
    op: BinaryOp,
    left_expr: &Expr,
    left: LoweredValue,
    right: &Expr,
) -> Result<LoweredValue> {
    let left_value = proven_number_f64(ctx, left_expr, left);
    let right_value = match crate::try_lower!(ctx, lower_numeric_operand_value(ctx, right))? {
        Some(lowered) => proven_number_f64(ctx, right, lowered),
        None => {
            let value = lower_expr(ctx, right)?;
            oob_nan::number_or_undefined_f64(ctx, right, value)
        }
    };

    crate::verify_facts::zero_sign::absorb_ops(ctx, left_expr, right, &left_value, &right_value);
    let value = match op {
        BinaryOp::Add => ctx.block().fadd(&left_value, &right_value),
        BinaryOp::Sub => ctx.block().fsub(&left_value, &right_value),
        BinaryOp::Mul => ctx.block().fmul(&left_value, &right_value),
        BinaryOp::Div => ctx.block().fdiv(&left_value, &right_value),
        BinaryOp::Mod => ctx.block().frem(&left_value, &right_value),
        _ => unreachable!("non-arithmetic op filtered above"),
    };
    let lowered = LoweredValue::f64(value);
    ctx.record_lowered_value(
        "Binary",
        None,
        "ordinary_expr_value.numeric_binary_f64",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        vec![format!("op={op:?}")],
    );
    Ok(lowered)
}

fn lower_numeric_operand_value(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<Option<LoweredValue>> {
    if let Expr::LocalGet(id) = expr {
        if let Some(slot) = ctx.i32_counter_slots.get(id).cloned() {
            let value = ctx.block().load(I32, &slot);
            let lowered = if ctx.unsigned_i32_locals.contains(id) {
                LoweredValue::u32(value)
            } else {
                LoweredValue::i32(value)
            };
            ctx.record_lowered_value(
                "LocalGet",
                Some(*id),
                "ordinary_expr_value.local_i32_operand",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            return Ok(Some(lowered));
        }
    }
    if let Some(lowered) = crate::try_lower!(ctx, lower_packed_u32_loop_index_get(ctx, expr))? {
        return Ok(Some(lowered));
    }
    lower_expr_value(ctx, expr)
}

/// The f64 of the operand `e` proven a Number whose native value is already
/// emitted: the native conversion, else its JS value (a Number's JS value is
/// its f64; an element read that may find no element converts its
/// `undefined`, [`oob_nan::number_or_undefined_f64`]).
fn proven_number_f64(ctx: &mut FnCtx<'_>, e: &Expr, lowered: LoweredValue) -> String {
    match native_number_to_f64(ctx, &lowered) {
        Some(value) => value,
        None => {
            let value = materialize_js_value(ctx, lowered, MaterializationReason::RuntimeApi);
            oob_nan::number_or_undefined_f64(ctx, e, value)
        }
    }
}

/// `rep` is a native scalar [`native_number_to_f64`] converts.
fn native_number_rep(rep: &NativeRep) -> bool {
    matches!(
        rep,
        NativeRep::F64
            | NativeRep::F32
            | NativeRep::I8
            | NativeRep::I16
            | NativeRep::I32
            | NativeRep::U8
            | NativeRep::U16
            | NativeRep::U32
            | NativeRep::BufferLen
            | NativeRep::I64
            | NativeRep::ISize
            | NativeRep::U64
            | NativeRep::USize
            | NativeRep::HandleId
    )
}

fn native_number_to_f64(ctx: &mut FnCtx<'_>, lowered: &LoweredValue) -> Option<String> {
    match &lowered.rep {
        NativeRep::F64 => Some(lowered.value.clone()),
        NativeRep::F32 => Some(ctx.block().fpext(F32, &lowered.value, DOUBLE)),
        NativeRep::I8 => {
            let widened = ctx.block().sext(I8, &lowered.value, I32);
            Some(ctx.block().sitofp(I32, &widened, DOUBLE))
        }
        NativeRep::I16 => {
            let widened = ctx.block().sext(I16, &lowered.value, I32);
            Some(ctx.block().sitofp(I32, &widened, DOUBLE))
        }
        NativeRep::I32 => Some(ctx.block().sitofp(I32, &lowered.value, DOUBLE)),
        NativeRep::U8 => {
            let widened = ctx.block().zext(I8, &lowered.value, I32);
            Some(ctx.block().uitofp(I32, &widened, DOUBLE))
        }
        NativeRep::U16 => {
            let widened = ctx.block().zext(I16, &lowered.value, I32);
            Some(ctx.block().uitofp(I32, &widened, DOUBLE))
        }
        NativeRep::U32 | NativeRep::BufferLen => {
            Some(ctx.block().uitofp(I32, &lowered.value, DOUBLE))
        }
        NativeRep::I64 | NativeRep::ISize => Some(ctx.block().call(
            DOUBLE,
            "js_native_abi_materialize_i64",
            &[(I64, &lowered.value)],
        )),
        NativeRep::U64 | NativeRep::USize | NativeRep::HandleId => Some(ctx.block().call(
            DOUBLE,
            "js_native_abi_materialize_u64",
            &[(I64, &lowered.value)],
        )),
        _ => None,
    }
}

fn small_bigint_literal_i128(raw: &str) -> Option<i128> {
    let normalized = raw.replace('_', "");
    let s = normalized.strip_suffix('n').unwrap_or(&normalized);
    let (negative, digits) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if digits.is_empty() {
        return None;
    }
    let (radix, digits) = if let Some(rest) = digits
        .strip_prefix("0x")
        .or_else(|| digits.strip_prefix("0X"))
    {
        (16, rest)
    } else if let Some(rest) = digits
        .strip_prefix("0o")
        .or_else(|| digits.strip_prefix("0O"))
    {
        (8, rest)
    } else if let Some(rest) = digits
        .strip_prefix("0b")
        .or_else(|| digits.strip_prefix("0B"))
    {
        (2, rest)
    } else {
        (10, digits)
    };
    if digits.is_empty() {
        return None;
    }
    let magnitude = i128::from_str_radix(digits, radix).ok()?;
    if negative {
        magnitude.checked_neg()
    } else {
        Some(magnitude)
    }
}

fn lower_bitwise_operand_i32(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<Option<String>> {
    crate::try_lower!(ctx, lower_bitwise_operand_i32_inner(ctx, expr))
}

fn lower_bitwise_operand_i32_inner(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<Option<String>> {
    if let Expr::Integer(value) = expr {
        return Ok(Some((*value as i32).to_string()));
    }
    // R-I32-NEG-CLZ: the operator ToInt32s its operand, and for every Number
    // ToInt32(-x) = 0 - ToInt32(x). An `x` with an i32 here is a Number; any
    // other `x` (a BigInt, an object with `valueOf`) emits nothing and keeps
    // the generic `-x`.
    if let Expr::Unary {
        op: perry_hir::UnaryOp::Neg,
        operand,
    } = expr
    {
        return Ok(lower_bitwise_operand_i32(ctx, operand)?.map(|v| ctx.block().sub(I32, "0", &v)));
    }
    if matches!(expr, Expr::IterResultGetValue) {
        return Ok(Some(
            lower_expr_native(ctx, expr, ExpectedNativeRep::I32)?.value,
        ));
    }
    if let Expr::LocalGet(id) = expr {
        if let Some(slot) = ctx.i32_counter_slots.get(id).cloned() {
            return Ok(Some(ctx.block().load(I32, &slot)));
        }
        // R-U32-LANE: ToInt32 of an exact integer is its low 32 bits.
        if let Some(low) = exact_local::load_i32(ctx, *id) {
            return Ok(Some(low));
        }
        // R-TOINT32-LOCAL: ToInt32 of a lane local is its lane.
        // INT64D / R-U32-LANE: ToInt32 of an integer-slot local is the low
        // 32 bits of its integer.
        let lane = u8_arith::lower_local_toint32(ctx, *id)?;
        if let Some(int) = lane.or_else(|| int64_local::load_low32(ctx, *id)) {
            return Ok(Some(int));
        }
    }

    // Region proofs cover bounds-checked typed-array reads such as
    // `P[++i]`. `lower_expr_value` intentionally does not expose every such
    // read, but the native-i32 lowering has the exact checked access path we
    // need for a bitwise operand.
    //
    // A bare local without an actual i32 slot is different: membership in
    // `integer_locals` proves integer-valued writes, not an i32-range value.
    // Sending such a local through `lower_expr_native_i32` falls back to a
    // bare `fptosi f64 -> i32`. After `c *= 1103515245; c += 12345`, that is
    // poison rather than ECMAScript ToInt32. Let the F64 arm below apply its
    // program-point range proof and otherwise use `toint32_wrap`.
    if !matches!(expr, Expr::LocalGet(_)) && can_lower_expr_as_i32_in_current_region(ctx, expr) {
        return Ok(Some(
            lower_expr_native(ctx, expr, ExpectedNativeRep::I32)?.value,
        ));
    }

    // R-DV-LANE: a facts-proven DataView integer read, and a conditional of
    // operands, are the operator's i32 without a Number in between.
    if let Some(value) = i32_fast_path::try_lower_toint32_only_operand(ctx, expr)? {
        return Ok(Some(value));
    }

    // An element that the guard of its loop proved a u32 has its 32 bits from
    // one conversion, without the range test of a general ToInt32. (One proven
    // an i32 was taken above.)
    if let Some(lowered) = lower_packed_u32_loop_index_get(ctx, expr)? {
        return Ok(Some(lowered.value));
    }

    // The guard of a packed loop copy proved the element a Number: ToInt32 of
    // it needs neither a test nor the dynamic operator, whose Number result
    // would take the running value of `s ^= a[i]` through a double.
    if crate::stmt::stable_packed_loop::has_numeric_index_fact(ctx, expr) {
        let value = lower_expr(ctx, expr)?;
        return Ok(Some(ctx.toint32_wrap(&value)));
    }

    let lowered = match crate::try_lower!(ctx, lower_numeric_operand_value(ctx, expr))? {
        Some(lowered) => lowered,
        // Mutable numeric accumulators do not have a stable plain-f64 slot
        // proof for `lower_expr_value`, even when the whole-region write proof
        // establishes that every value is a Number.  Materialize only this
        // non-recursive leaf and apply the bitwise operator's required
        // ToInt32 conversion; nested bitwise expressions continue through the
        // native structural path above.
        None if matches!(expr, Expr::LocalGet(id)
                if crate::type_analysis::local_is_number(ctx, *id)) =>
        {
            let value = lower_expr(ctx, expr)?;
            return Ok(Some(if is_known_i32_range(ctx, expr) {
                ctx.block().toint32_fast(&value)
            } else {
                ctx.toint32_wrap(&value)
            }));
        }
        None => return Ok(None),
    };
    let value = match lowered.rep {
        NativeRep::I32 | NativeRep::U32 | NativeRep::BufferLen => lowered.value,
        NativeRep::I8 => {
            let raw = lowered.value;
            ctx.block().sext(I8, &raw, I32)
        }
        NativeRep::I16 => {
            let raw = lowered.value;
            ctx.block().sext(I16, &raw, I32)
        }
        NativeRep::U8 => {
            let raw = lowered.value;
            ctx.block().zext(I8, &raw, I32)
        }
        NativeRep::U16 => {
            let raw = lowered.value;
            ctx.block().zext(I16, &raw, I32)
        }
        NativeRep::I1 => {
            let raw = lowered.value;
            ctx.block().zext(I1, &raw, I32)
        }
        NativeRep::F64 => {
            if is_known_i32_range(ctx, expr) {
                ctx.block().toint32_fast(&lowered.value)
            } else {
                ctx.toint32_wrap(&lowered.value)
            }
        }
        NativeRep::F32 => {
            let widened = ctx.block().fpext(F32, &lowered.value, DOUBLE);
            ctx.toint32_wrap(&widened)
        }
        // The operand is emitted: answering `None` here would evaluate it again.
        _ => {
            let boxed = materialize_js_value(ctx, lowered, MaterializationReason::RuntimeApi);
            let number = ctx
                .block()
                .call(DOUBLE, "js_number_coerce", &[(DOUBLE, &boxed)]);
            ctx.toint32_wrap(&number)
        }
    };
    Ok(Some(value))
}

fn lower_bitwise_binary_value(
    ctx: &mut FnCtx<'_>,
    op: BinaryOp,
    left: &Expr,
    right: &Expr,
) -> Result<Option<LoweredValue>> {
    if !bitwise_binary_has_native_form(ctx, op, left, right) {
        return Ok(None);
    }
    let Some(left_i32) = lower_bitwise_operand_i32(ctx, left)? else {
        return Ok(None);
    };
    finish_bitwise_binary(ctx, op, left_i32, right).map(Some)
}

/// The static half of [`lower_bitwise_binary_value`]: a bitwise operator on
/// operands neither of which is a BigInt.
fn bitwise_binary_has_native_form(
    ctx: &FnCtx<'_>,
    op: BinaryOp,
    left: &Expr,
    right: &Expr,
) -> bool {
    matches!(
        op,
        BinaryOp::BitAnd
            | BinaryOp::BitOr
            | BinaryOp::BitXor
            | BinaryOp::Shl
            | BinaryOp::Shr
            | BinaryOp::UShr
    ) && !is_bigint_expr(ctx, left)
        && !is_bigint_expr(ctx, right)
}

/// The rest of [`lower_bitwise_binary_value`] once the left operand is
/// emitted as `left_i32`, and its effects with it: it always produces the
/// value (a `None` here would make the generic lowering evaluate `left` a
/// second time: `b | (s[p++] << k)` read two bytes and advanced `p` by 2).
fn finish_bitwise_binary(
    ctx: &mut FnCtx<'_>,
    op: BinaryOp,
    left_i32: String,
    right: &Expr,
) -> Result<LoweredValue> {
    let Some(right_i32) = lower_bitwise_operand_i32(ctx, right)? else {
        let right_value = lower_expr(ctx, right)?;
        let value = binary::lower_bitwise_i32_left(ctx, op, &left_i32, &right_value);
        let lowered = LoweredValue::f64(value);
        ctx.record_lowered_value(
            "Binary",
            None,
            "ordinary_expr_value.bitwise_i32_left_value_right",
            &lowered,
            None,
            None,
            None,
            false,
            false,
            vec![format!("op={op:?}")],
        );
        return Ok(lowered);
    };

    let value = match op {
        BinaryOp::BitAnd => ctx.block().and(I32, &left_i32, &right_i32),
        BinaryOp::BitOr => ctx.block().or(I32, &left_i32, &right_i32),
        BinaryOp::BitXor => ctx.block().xor(I32, &left_i32, &right_i32),
        // JS masks shift counts to 5 bits (`count & 31`); an LLVM i32 shift
        // with a count >= 32 is UB, so `x << 40` etc. must mask first.
        BinaryOp::Shl => {
            let shift = ctx.block().and(I32, &right_i32, "31");
            ctx.block().shl(I32, &left_i32, &shift)
        }
        BinaryOp::Shr => {
            let shift = ctx.block().and(I32, &right_i32, "31");
            ctx.block().ashr(I32, &left_i32, &shift)
        }
        BinaryOp::UShr => {
            let shift = ctx.block().and(I32, &right_i32, "31");
            ctx.block().lshr(I32, &left_i32, &shift)
        }
        _ => unreachable!("non-bitwise op filtered above"),
    };
    let lowered = if matches!(op, BinaryOp::UShr) {
        LoweredValue::u32(value)
    } else {
        LoweredValue::i32(value)
    };
    ctx.record_lowered_value(
        "Binary",
        None,
        if matches!(op, BinaryOp::UShr) {
            "ordinary_expr_value.bitwise_u32"
        } else {
            "ordinary_expr_value.bitwise_i32"
        },
        &lowered,
        None,
        None,
        None,
        false,
        false,
        vec![format!("op={op:?}")],
    );
    Ok(lowered)
}

/// `left <op> right` once both operands are evaluated: `left` as its native
/// value, `right` as a JS value. Nothing is evaluated again; the comparison
/// is the generic one on the two JS values (two plain Numbers compare
/// inline, everything else through the runtime helper).
fn compare_emitted_operands(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: LoweredValue,
    right: String,
) -> LoweredValue {
    let l = materialize_js_value(ctx, left, MaterializationReason::RuntimeApi);
    let boxed = compare::lower_js_values(ctx, op, &l, &right);
    let lowered = LoweredValue::js_value(boxed);
    ctx.record_lowered_value(
        "Compare",
        None,
        "ordinary_expr_value.compare_emitted_operands",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        vec![format!("op={op:?}")],
    );
    lowered
}

/// `left <op> right` when `left` is emitted and `right` has no native
/// value: `right`'s generic value, then [`compare_emitted_operands`]. A left
/// held as a JS value (it may be a reference) is rooted across `right`,
/// which can collect; a native scalar needs no root.
fn compare_emitted_left(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: LoweredValue,
    right: &Expr,
) -> Result<LoweredValue> {
    if native_number_rep(&left.rep) || matches!(left.rep, NativeRep::I1) {
        let r = lower_expr(ctx, right)?;
        return Ok(compare_emitted_operands(ctx, op, left, r));
    }
    let l = materialize_js_value(ctx, left, MaterializationReason::RuntimeApi);
    crate::rooting::with_scoped_values(ctx, &[(l.as_str(), None)], |ctx, reads| {
        let r = lower_expr(ctx, right)?;
        let l = lower_expr(ctx, &reads[0])?;
        Ok(compare_emitted_operands(
            ctx,
            op,
            LoweredValue::js_value(l),
            r,
        ))
    })
}

fn lower_compare_value(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: &Expr,
    right: &Expr,
) -> Result<Option<LoweredValue>> {
    if let Some(lowered) = crate::try_lower!(
        ctx,
        lower_async_i32_control_const_compare(ctx, op, left, right)
    )? {
        return Ok(Some(lowered));
    }
    if let Some(bit) = crate::try_lower!(
        ctx,
        typed_element::try_lower_relational(ctx, op, left, right)
    )? {
        let lowered = LoweredValue::i1(bit);
        ctx.record_lowered_value(
            "Compare",
            None,
            "ordinary_expr_value.typed_element_relational_i1",
            &lowered,
            None,
            None,
            None,
            false,
            false,
            vec![format!("op={op:?}")],
        );
        return Ok(Some(lowered));
    }
    // An integer product, sum or difference the intervals bound is compared
    // as integers (`int_product`).
    if let Some(bit) = crate::try_lower!(ctx, int_product::try_lower_compare(ctx, op, left, right))?
    {
        let lowered = LoweredValue::i1(bit);
        ctx.record_lowered_value(
            "Compare",
            None,
            "ordinary_expr_value.int_product_i1",
            &lowered,
            None,
            None,
            None,
            false,
            false,
            vec![format!("op={op:?}")],
        );
        return Ok(Some(lowered));
    }
    // #5497 Lever E: Boolean relational operands already held as native i1 do
    // not need to be NaN-boxed and sent through the full Abstract Relational
    // Comparison helper. For a Boolean paired with another proven Boolean or
    // a canonical raw f64, ToPrimitive/ToNumber is exactly `uitofp i1` and the
    // comparison is a native `fcmp`.
    //
    // Keep annotation-only booleans and non-canonical numeric reads out. A
    // `boolean`/`number` declaration may hold an arbitrary value through
    // `any`, and only the dynamic helper preserves that case.
    let left_bool = can_lower_proven_boolean_to_number(ctx, left);
    let right_bool = can_lower_proven_boolean_to_number(ctx, right);
    let relational = matches!(
        op,
        CompareOp::Lt | CompareOp::Le | CompareOp::Gt | CompareOp::Ge
    );
    if relational
        && (left_bool || right_bool)
        && (left_bool || crate::type_analysis::expr_produces_canonical_raw_f64(ctx, left))
        && (right_bool || crate::type_analysis::expr_produces_canonical_raw_f64(ctx, right))
    {
        let left_value = if left_bool {
            try_lower_proven_boolean_to_number(ctx, left)?
                .expect("left_bool proved native Boolean lowering")
        } else {
            lower_expr(ctx, left)?
        };
        let right_value = if right_bool {
            try_lower_proven_boolean_to_number(ctx, right)?
                .expect("right_bool proved native Boolean lowering")
        } else {
            lower_expr(ctx, right)?
        };
        let predicate = match op {
            CompareOp::Lt => "olt",
            CompareOp::Le => "ole",
            CompareOp::Gt => "ogt",
            CompareOp::Ge => "oge",
            _ => unreachable!("relational gate checked above"),
        };
        let lowered = LoweredValue::i1(ctx.block().fcmp(predicate, &left_value, &right_value));
        ctx.record_lowered_value(
            "Compare",
            None,
            "ordinary_expr_value.boolean_numeric_compare_i1",
            &lowered,
            None,
            None,
            None,
            false,
            false,
            vec![
                format!("op={op:?}"),
                "proof=native_i1_and_canonical_f64".to_string(),
            ],
        );
        return Ok(Some(lowered));
    }
    if matches!(op, CompareOp::Eq | CompareOp::Ne)
        && is_bool_expr(ctx, left)
        && is_bool_expr(ctx, right)
    {
        let Some(left) = lower_expr_value(ctx, left)? else {
            return Ok(None);
        };
        return finish_boolean_compare(ctx, op, left, right).map(Some);
    }

    if !is_numeric_expr(ctx, left) || !is_numeric_expr(ctx, right) {
        return Ok(None);
    }
    let Some(left) = lower_expr_value(ctx, left)? else {
        return Ok(None);
    };
    finish_numeric_compare(ctx, op, left, right).map(Some)
}

/// `left == right` / `!=` on two Booleans once `left` is emitted: it always
/// produces the value (see [`finish_numeric_compare`]).
fn finish_boolean_compare(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: LoweredValue,
    right: &Expr,
) -> Result<LoweredValue> {
    let right = match lower_expr_value(ctx, right)? {
        Some(right) => right,
        None => return compare_emitted_left(ctx, op, left, right),
    };
    if matches!(left.rep, NativeRep::I1) && matches!(right.rep, NativeRep::I1) {
        let value = if matches!(op, CompareOp::Ne) {
            ctx.block().icmp_ne(I1, &left.value, &right.value)
        } else {
            ctx.block().icmp_eq(I1, &left.value, &right.value)
        };
        let lowered = LoweredValue::i1(value);
        ctx.record_lowered_value(
            "Compare",
            None,
            "ordinary_expr_value.boolean_compare_i1",
            &lowered,
            None,
            None,
            None,
            false,
            false,
            vec![format!("op={op:?}")],
        );
        return Ok(lowered);
    }
    let r = materialize_js_value(ctx, right, MaterializationReason::RuntimeApi);
    Ok(compare_emitted_operands(ctx, op, left, r))
}

/// `left <op> right` on two Numbers once `left` is emitted: from here the
/// comparison is finished, whatever `right` lowers to. A `None` would make
/// the generic lowering evaluate the left operand again (`s[p++] < k`
/// advanced `p` by 2, #16715).
fn finish_numeric_compare(
    ctx: &mut FnCtx<'_>,
    op: CompareOp,
    left: LoweredValue,
    right: &Expr,
) -> Result<LoweredValue> {
    let right = match lower_expr_value(ctx, right)? {
        Some(right) => right,
        None => return compare_emitted_left(ctx, op, left, right),
    };
    if !matches!(left.rep, NativeRep::F64) || !matches!(right.rep, NativeRep::F64) {
        let r = materialize_js_value(ctx, right, MaterializationReason::RuntimeApi);
        return Ok(compare_emitted_operands(ctx, op, left, r));
    }
    let predicate = match op {
        CompareOp::Eq | CompareOp::LooseEq => "oeq",
        CompareOp::Ne | CompareOp::LooseNe => "une",
        CompareOp::Lt => "olt",
        CompareOp::Le => "ole",
        CompareOp::Gt => "ogt",
        CompareOp::Ge => "oge",
    };
    let lowered = LoweredValue::i1(ctx.block().fcmp(predicate, &left.value, &right.value));
    ctx.record_lowered_value(
        "Compare",
        None,
        "ordinary_expr_value.numeric_compare_i1",
        &lowered,
        None,
        None,
        None,
        false,
        false,
        vec![format!("op={op:?}")],
    );
    Ok(lowered)
}

/// Lower the representation-first subset of ordinary expressions to a native
/// value. The compatibility `lower_expr` path below materializes this value
/// when an existing caller still expects the generic JSValue/`double` ABI.
///
/// `Ok(None)` means "no native form" and emits nothing: every caller lowers
/// the expression again ([`crate::try_lower`] checks it in debug builds).
pub(crate) fn lower_expr_value(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<Option<LoweredValue>> {
    crate::try_lower!(ctx, lower_expr_value_inner(ctx, expr))
}

fn lower_expr_value_inner(ctx: &mut FnCtx<'_>, expr: &Expr) -> Result<Option<LoweredValue>> {
    let _fallback = crate::fallback_diag::enter_expr(ctx, expr);
    let _consumed = crate::facts_consumed::enter(expr, &ctx.func.name);
    crate::verify_facts::dead_site(ctx, expr);
    match expr {
        Expr::Bool(value) => {
            let lowered = LoweredValue::i1(if *value { "true" } else { "false" });
            ctx.record_lowered_value(
                "Bool",
                None,
                "ordinary_expr_value.boolean_literal_i1",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::Integer(value) => {
            let lowered = LoweredValue::f64(double_literal(*value as f64));
            ctx.record_lowered_value(
                "Integer",
                None,
                "ordinary_expr_value.numeric_literal_f64",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::Number(value) => {
            let lowered = LoweredValue::f64(double_literal(*value));
            ctx.record_lowered_value(
                "Number",
                None,
                "ordinary_expr_value.numeric_literal_f64",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::BigInt(raw) => {
            let Some(value) = small_bigint_literal_i128(raw) else {
                let lowered = LoweredValue::js_value("0.0");
                ctx.record_lowered_value_with_access_mode(
                    "BigInt",
                    None,
                    "ordinary_expr_value.small_bigint_literal_rejected",
                    &lowered,
                    None,
                    None,
                    Some(BufferAccessMode::DynamicFallback),
                    Some(MaterializationReason::RuntimeApi),
                    false,
                    false,
                    vec![
                        "small_bigint_rejected=literal_outside_i128_or_invalid".to_string(),
                        "fallback=js_bigint_from_string".to_string(),
                    ],
                );
                return Ok(None);
            };
            let lowered = LoweredValue::small_bigint(value.to_string());
            ctx.record_lowered_value(
                "BigInt",
                None,
                "ordinary_expr_value.small_bigint_literal_i128",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                vec![
                    "proof=bigint_literal_fits_i128".to_string(),
                    "public_semantics=materialize_bigint_object_before_js_boundary".to_string(),
                ],
            );
            Ok(Some(lowered))
        }
        Expr::IterResultGetValue => {
            // Do NOT speculatively lower to the coercing `_f64` variant here.
            // `lower_expr` tries `lower_expr_value` first for every expression,
            // so an unconditional f64 lowering would numerically coerce EVERY
            // await/yield result (the value carried by `AsyncStepChain` /
            // `AsyncStepDone` and read back into the next step) — turning an
            // awaited object/string/array into `NaN`. The value is an arbitrary
            // JSValue, so fall through to the boxed `js_iter_result_get_value`
            // (misc_methods). Genuinely-numeric consumers (bitwise operands,
            // `i32_fast_path`) request a native rep explicitly via
            // `lower_expr_native`, which keeps its own raw-f64/i32/i1 reads.
            Ok(None)
        }
        // R-INT-CELL (`scope_env::int_cell`): an int cell's read is its i32,
        // its store the stored value's i32 (the expression yields the value).
        Expr::LocalGet(id) if crate::scope_env::int_cell::is_int_cell(ctx, *id) => {
            crate::scope_env::int_cell::lower_get(ctx, *id).map(Some)
        }
        Expr::LocalSet(id, value) if crate::scope_env::int_cell::is_int_cell(ctx, *id) => {
            crate::scope_env::int_cell::lower_set(ctx, *id, value).map(Some)
        }
        Expr::LocalGet(id) if is_compiler_private_async_i32_control_local(ctx, *id) => {
            let Some(ptr) = load_boxed_local_pointer(ctx, *id)? else {
                return Ok(None);
            };
            let value = generator_control_slots::load_i32(ctx, *id, &ptr);
            let lowered = LoweredValue::i32(value);
            ctx.record_lowered_value(
                "LocalGet",
                Some(*id),
                "compiler_private_async_control.local_i32",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::LocalGet(id) if is_compiler_private_async_i1_control_local(ctx, *id) => {
            let Some(ptr) = load_boxed_local_pointer(ctx, *id)? else {
                return Ok(None);
            };
            let value = generator_control_slots::load_i1(ctx, *id, &ptr);
            let lowered = LoweredValue::i1(value);
            ctx.record_lowered_value(
                "LocalGet",
                Some(*id),
                "compiler_private_async_control.local_i1",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::LocalGet(id) if is_plain_i1_local(ctx, *id) => {
            let slot = ctx
                .i1_local_slots
                .get(id)
                .cloned()
                .expect("is_plain_i1_local checked local storage");
            let value = ctx.block().load(I1, &slot);
            let lowered = LoweredValue::i1(value);
            ctx.record_lowered_value(
                "LocalGet",
                Some(*id),
                "ordinary_expr_value.local_i1",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::LocalGet(id)
            if crate::stmt::stable_packed_loop::u32_view_derived_local_slot(ctx, *id).is_some() =>
        {
            let slot = crate::stmt::stable_packed_loop::u32_view_derived_local_slot(ctx, *id)
                .expect("guarded derived-u32 slot");
            let lowered = LoweredValue::u32(ctx.block().load(I32, &slot));
            ctx.record_lowered_value(
                "LocalGet",
                Some(*id),
                "stable_packed_u32_view_derived_local",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::LocalGet(id) if is_plain_f64_local(ctx, *id) => {
            let slot = ctx
                .locals
                .get(id)
                .cloned()
                .expect("is_plain_f64_local checked local storage");
            let value = ctx.block().load(DOUBLE, &slot);
            let lowered = LoweredValue::f64(value);
            ctx.record_lowered_value(
                "LocalGet",
                Some(*id),
                "ordinary_expr_value.local_f64",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::LocalSet(id, value) if is_compiler_private_async_i32_control_local(ctx, *id) => {
            invalidate_local_write_facts(ctx, *id);
            record_local_value_alias_for_write(ctx, *id, value.as_ref());
            let Some(ptr) = load_boxed_local_pointer(ctx, *id)? else {
                return Ok(None);
            };
            let value_i32 = lower_i32_control_store_value(ctx, value)?;
            generator_control_slots::store_i32(ctx, *id, &ptr, &value_i32)?;
            record_native_arena_owner_assignment(ctx, *id, value.as_ref());
            record_int_facts_for_local_set(ctx, *id, value);
            let lowered = LoweredValue::i32(value_i32);
            ctx.record_lowered_value(
                "LocalSet",
                Some(*id),
                "compiler_private_async_control.local_set_i32",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::LocalSet(id, value) if is_compiler_private_async_i1_control_local(ctx, *id) => {
            invalidate_local_write_facts(ctx, *id);
            record_local_value_alias_for_write(ctx, *id, value.as_ref());
            let Some(ptr) = load_boxed_local_pointer(ctx, *id)? else {
                return Ok(None);
            };
            let value_i1 = lower_i1_control_store_value(ctx, value)?;
            generator_control_slots::store_i1(ctx, *id, &ptr, &value_i1)?;
            record_native_arena_owner_assignment(ctx, *id, value.as_ref());
            let lowered = LoweredValue::i1(value_i1);
            ctx.record_lowered_value(
                "LocalSet",
                Some(*id),
                "compiler_private_async_control.local_set_i1",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::LocalSet(id, value) if is_plain_i1_local(ctx, *id) => {
            invalidate_local_write_facts(ctx, *id);
            record_local_value_alias_for_write(ctx, *id, value.as_ref());
            let Some(lowered) = lower_expr_value(ctx, value)? else {
                ctx.i1_local_slots.remove(id);
                return Ok(None);
            };
            // The value is emitted: answering `None` here would evaluate it again.
            let lowered = if matches!(lowered.rep, NativeRep::I1) {
                lowered
            } else {
                let boxed = materialize_js_value(ctx, lowered, MaterializationReason::RuntimeApi);
                LoweredValue::i1(crate::lower_conditional::lower_truthy(ctx, &boxed, value))
            };
            let i1_slot = ctx
                .i1_local_slots
                .get(id)
                .cloned()
                .expect("is_plain_i1_local checked local storage");
            ctx.block().store(I1, &lowered.value, &i1_slot);
            if let Some(slot) = ctx.locals.get(id).cloned() {
                let shadow = box_i1_for_compat_shadow(ctx, &lowered.value);
                ctx.block().store(DOUBLE, &shadow, &slot);
                emit_shadow_slot_update_for_expr(ctx, *id, &shadow, value);
            }
            record_native_arena_owner_assignment(ctx, *id, value.as_ref());
            ctx.record_lowered_value(
                "LocalSet",
                Some(*id),
                "ordinary_expr_value.local_set_i1",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::LocalSet(id, value) if is_plain_f64_local(ctx, *id) => {
            invalidate_local_write_facts(ctx, *id);
            record_local_value_alias_for_write(ctx, *id, value.as_ref());
            let Some(lowered) = lower_expr_value(ctx, value)? else {
                return Ok(None);
            };
            let Some(stored_value) = native_number_to_f64(ctx, &lowered) else {
                // The value is emitted, and is no native number: it is stored
                // as the JS value it is. Answering `None` here would evaluate
                // it again.
                let boxed = materialize_js_value(ctx, lowered, MaterializationReason::RuntimeApi);
                literals_vars::bind_lowered_value_to_local(ctx, *id, &boxed, value)?;
                return Ok(Some(LoweredValue::js_value(boxed)));
            };
            let slot = ctx
                .locals
                .get(id)
                .cloned()
                .expect("is_plain_f64_local checked local storage");
            ctx.block().store(DOUBLE, &stored_value, &slot);
            emit_shadow_slot_update_for_expr(ctx, *id, &stored_value, value);
            record_native_arena_owner_assignment(ctx, *id, value.as_ref());
            record_int_facts_for_local_set(ctx, *id, value);
            ctx.record_lowered_value(
                "LocalSet",
                Some(*id),
                if matches!(lowered.rep, NativeRep::F64) {
                    "ordinary_expr_value.local_set_f64"
                } else {
                    "ordinary_expr_value.local_set_numeric_native"
                },
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::Logical {
            op: perry_hir::LogicalOp::And | perry_hir::LogicalOp::Or,
            ..
        } => binary::lower_boolean_logical_value(ctx, expr),
        Expr::Compare {
            op, left, right, ..
        } => {
            // R-TA-INT-CMP: integer element reads compare as integers.
            if let Some((_, then_l, else_l)) = ctx
                .branch_test
                .take_if(|(at, _, _)| *at == expr as *const Expr as usize)
            {
                if typed_element::try_branch_int_compare(
                    ctx,
                    *op,
                    left,
                    right,
                    |ctx| compare::lower_unfused(ctx, expr),
                    &then_l,
                    &else_l,
                )? {
                    // The block is terminated; the `if` emits no branch.
                    return Ok(Some(LoweredValue::i1("false".to_string())));
                }
            }
            if let Some(bit) = typed_element::try_lower_int_compare(ctx, *op, left, right, |ctx| {
                compare::lower_unfused(ctx, expr)
            })? {
                return Ok(Some(LoweredValue::i1(bit)));
            }
            literals_vars::with_compare_operand_read(ctx, left, right, |ctx| {
                lower_compare_value(ctx, *op, left, right)
            })
        }
        Expr::Unary {
            op: UnaryOp::Not,
            operand,
        } => {
            let Some(lowered_operand) = lower_expr_value(ctx, operand)? else {
                return Ok(None);
            };
            // The operand is emitted: answering `None` here would evaluate it again.
            let truthy = if matches!(lowered_operand.rep, NativeRep::I1) {
                lowered_operand.value
            } else {
                let boxed =
                    materialize_js_value(ctx, lowered_operand, MaterializationReason::RuntimeApi);
                crate::lower_conditional::lower_truthy(ctx, &boxed, operand)
            };
            let lowered = LoweredValue::i1(ctx.block().xor(I1, &truthy, "true"));
            ctx.record_lowered_value(
                "Unary",
                None,
                "ordinary_expr_value.boolean_not_i1",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::Unary {
            op: UnaryOp::BitNot,
            operand,
        } => unary::lower_bitnot_value(ctx, operand),
        Expr::BooleanCoerce(operand) if matches!(operand.as_ref(), Expr::IterResultGetValue) => {
            step_cells::publish(ctx);
            let value_i32 = ctx.block().call(I32, "js_iter_result_get_value_i1", &[]);
            let value = ctx.block().icmp_ne(I32, &value_i32, "0");
            let lowered = LoweredValue::i1(value);
            ctx.record_lowered_value(
                "IterResultGetValue",
                None,
                "compiler_private_async_iter_result_get_i1",
                &lowered,
                None,
                None,
                None,
                false,
                false,
                vec!["slot_kind=raw_i1_or_truthy_jsvalue".to_string()],
            );
            Ok(Some(lowered))
        }
        Expr::BooleanCoerce(operand) => {
            let Some(lowered_operand) = lower_expr_value(ctx, operand)? else {
                return Ok(None);
            };
            // The operand is emitted: answering `None` here would evaluate it again.
            let (lowered, note) = if matches!(lowered_operand.rep, NativeRep::I1) {
                (
                    lowered_operand,
                    "ordinary_expr_value.boolean_coerce_i1_identity",
                )
            } else {
                let boxed =
                    materialize_js_value(ctx, lowered_operand, MaterializationReason::RuntimeApi);
                let truthy = crate::lower_conditional::lower_truthy(ctx, &boxed, operand);
                (
                    LoweredValue::i1(truthy),
                    "ordinary_expr_value.boolean_coerce_i1",
                )
            };
            ctx.record_lowered_value(
                "BooleanCoerce",
                None,
                note,
                &lowered,
                None,
                None,
                None,
                false,
                false,
                Vec::new(),
            );
            Ok(Some(lowered))
        }
        Expr::Binary {
            op, left, right, ..
        } => {
            // INTSUM1 R-EXACT-SUM: an exact integer chain past int32 is an
            // i64 sum, `sitofp` once (exact below 2^53).
            if matches!(op, BinaryOp::Add | BinaryOp::Sub | BinaryOp::Mul) {
                if let Some(d) = i32_fast_path::exact::try_lower_double(ctx, expr)? {
                    return Ok(Some(LoweredValue::f64(d)));
                }
            }
            if let Some(lowered) = lower_bitwise_binary_value(ctx, *op, left, right)? {
                return Ok(Some(lowered));
            }
            lower_numeric_binary_value(ctx, *op, left, right)
        }
        _ => Ok(None),
    }
}

/// `PERRY_BOX_CAPTURE_ENTRY_CELLS` gate (default on): resolve a read-only
/// boxed capture's cell pointer once at closure entry instead of calling
/// `js_box_get_bits` per read. `=0`/`off`/`false` restores the per-read calls
/// for A/B bisection.
pub(crate) fn box_capture_entry_cells_enabled() -> bool {
    use std::sync::OnceLock;
    static CACHED: OnceLock<bool> = OnceLock::new();
    *CACHED.get_or_init(|| {
        !matches!(
            std::env::var("PERRY_BOX_CAPTURE_ENTRY_CELLS").as_deref(),
            Ok("0") | Ok("off") | Ok("false")
        )
    })
}

#[cfg(test)]
mod virtual_getter_tests;

#[cfg(test)]
mod call_spread_function_method_tests;

pub(crate) use compare::try_lower_chain as try_lower_compare_chain;

#[cfg(test)]
mod compare_chain_tests;

#[cfg(test)]
mod byte_scanning_tests;

#[cfg(test)]
mod buffer_view_assignment_tests;
#[cfg(test)]
mod byte_prepass_tests;

#[cfg(test)]
mod array_layout_loop_tests;

#[cfg(test)]
mod buffer_bounds_source_tests;
#[cfg(test)]
mod sort_numeric_source_tests;

impl ElementShapeLoopFact {
    /// The header form predicted for the objects this record describes (`HeaderForm`:
    /// every ordinary object has the meta word today). Sites take their slot base
    /// from here, never from the type byte.
    pub(crate) fn form(&self) -> crate::target_layout::HeaderForm {
        crate::target_layout::HeaderForm::Meta
    }
}
