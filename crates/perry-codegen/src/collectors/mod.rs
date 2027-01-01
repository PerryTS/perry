//! Basic AST walkers for collecting closures, extern func refs, let ids,
//! and ref ids from HIR statements and expressions.
//!
//! Split from a single 6,428-line file into topical sub-modules in
//! v0.5.1019 to satisfy the file-size CI gate. mod.rs is a re-export
//! hub — public-API shape (`crate::collectors::*`) is preserved.

mod all_pointer_arrays;
pub(crate) mod anon_key_adds;
pub(crate) mod bigint64_locals;
mod byte_read_key;
#[cfg(test)]
mod byte_read_key_tests;
mod cjs_scaffolding;
mod clamp_detect;
#[cfg(test)]
mod clamp_detect_tests;
mod class_accessors;
mod closures;
pub(crate) mod contents_stable;
#[cfg(test)]
mod contents_stable_tests;
pub(crate) mod definite_init;
mod escape_arrays;
mod escape_check;
mod escape_news;
mod escape_objects;
pub(crate) mod exact_i32_range;
#[cfg(test)]
mod exact_i32_range_source_tests;
mod flat_const_tables;
pub(crate) mod hir_facts;
mod hoisted_callback_calls;
mod hot_callees;
pub(crate) mod i32_locals;
mod index_uses;
mod int_valued_i64_locals;
mod int_valued_ta_locals;
mod integer_locals;
pub(crate) mod life_census;
pub(crate) mod life_claims;
mod literal_method_home;
mod local_refs;
mod loop_bounded_i32;
pub(crate) use loop_bounded_i32::{
    REASSOC_LIMIT, byte_receiver, collect_written_locals, with_set_fallback_local,
};
mod loop_pushed_arrays;
#[cfg(test)]
mod loop_pushed_arrays_tests;
mod mutation;
mod not_bigint_locals;
mod number_by_construction;
pub(crate) mod numeric_key_locals;
mod object_create_proto;
mod object_literal_exports;
mod param_ranges;
mod pointer_locals;
mod proven_args;
mod proven_this;
#[cfg(test)]
mod proven_this_routing_tests;
mod ptr_numarray;
pub(crate) mod ptr_shape;
mod ptr_shape_callbacks;
mod ptr_shape_elements;
mod ptr_shape_report;
mod ptr_shape_returns;
mod read_before_write;
pub(crate) mod receiver_regions;
#[cfg(test)]
mod receiver_regions_tests;
mod refs;
mod repsel_benefit;
mod safepoint_sites;
mod scalar_method_dispatch;
mod scalar_methods;
pub(crate) mod sealed_buffers;
pub mod segview;
#[cfg(test)]
mod segview_tests;
mod shadow_slots;
pub(crate) mod spec_abi_sites;
mod straight_line_stores;
pub(crate) mod suffix_strings;
mod this_as_value;
pub(crate) mod typed_locals;
mod uppercase_strings;
pub(crate) mod var_proof_scope;
#[cfg(test)]
mod walker_coverage_tests;

use perry_hir::Stmt;

// Public re-exports for the visible API.
pub use cjs_scaffolding::{
    CJS_WRAP_CREATE_REQUIRE_LOCAL, CjsPreambleCensus, census as cjs_preamble_census,
    is_cjs_wrapped_module,
};
pub use clamp_detect::{detect_clamp_u8, detect_clamp3, returns_i32_identity_arg, returns_integer};

// Internal-to-crate re-exports — explicit names because globs don't
// transitively expose through `pub(crate) use crate::collectors::*`.
pub(crate) use byte_read_key::{collect_numeric_typed_locals, uint8array_get_reads_a_byte};
pub(crate) use class_accessors::{is_class_getter, is_class_setter};
pub(crate) use closures::{collect_closures_in_expr, collect_closures_in_stmts};
pub(crate) use contents_stable::{contents_stable_bindings, option_stable_bindings};
pub(crate) use definite_init::DefiniteInit;
pub(crate) use escape_arrays::{MAX_SCALAR_OBJECT_FIELDS, const_index};
pub(crate) use escape_check::{check_escapes_in_stmts, find_new_candidates};
pub(crate) use escape_news::MAX_SCALAR_ARRAY_LEN;
pub(crate) use flat_const_tables::flat_const_tables;
pub(crate) use hir_facts::{
    NativeRegionFactGraph, collect_native_region_fact_graph,
    collect_native_region_fact_graph_with_spec_params, directly_accesses_byte_local,
};
pub(crate) use hoisted_callback_calls::{
    collect_hoisted_callback_calls, collect_loop_called_callee_bindings,
};
pub(crate) use hot_callees::{
    collect_alloc_hot_functions, collect_hot_loop_callees, collect_recursion_participants,
    collect_self_recursive_allocators,
};
pub(crate) use i32_locals::{
    collect_integer_let_ids, collect_localset_ids_in_stmts, is_strictly_i32_bounded_expr,
    is_ushr_zero,
};
pub(crate) use index_uses::{collect_direct_index_used_locals, collect_index_used_locals};
pub(crate) use int_valued_i64_locals::ceil_log2_abs;
pub(crate) use integer_locals::{
    collect_flat_row_aliases, is_int32_producing_expr, static_index_window,
};
pub(crate) use literal_method_home::literal_method_home_classes;
pub(crate) use local_refs::{expr_contains_local_get, mark_all_candidate_refs_in_expr};
pub(crate) use loop_pushed_arrays::{PushedArrays, loop_pushed_arrays};
pub(crate) use mutation::{
    body_contains_closure, declares_local, expr_contains_call, has_any_mutation,
};
pub(crate) use number_by_construction::collect_number_by_construction_locals;
pub(crate) use object_create_proto::{ObjectCreateProtos, object_create_protos};
pub(crate) use object_literal_exports::object_literal_facts;
pub(crate) use param_ranges::{ParamIntRanges, collect_param_int_ranges};
pub(crate) use pointer_locals::{ClosureWrites, collect_pointer_typed_locals};
pub(crate) use proven_args::{
    ProvenShapeArgPlan, method_proven_shape_args, pshape_args_method_name,
};
pub(crate) use proven_this::{
    accessor_proven_this,
    exportable_method_capabilities as exportable_proven_this_method_capabilities,
    inherited_accessor_proven_this, method_proven_this, prune_unregistered_clones,
    pshape_method_name, ptr_array_cache_fields, ptr_array_cache_method_name,
    ptr_array_cached_method, tower_route_profitable as pshape_tower_route_profitable,
};
pub(crate) use ptr_numarray::{NumArrayDensity, NumArrayLocal};
pub(crate) use ptr_shape::{FamilyProof, PtrShapeLocal, ptr_shape_locals_enabled};
pub(crate) use ptr_shape::{
    RegionNumberAssumptions, collect_numeric_by_construction_locals_in_region,
    region_number_flow_reads, region_store_value_is_number,
};
pub(crate) use ptr_shape_callbacks::collect_array_callback_shapes;
pub(crate) use ptr_shape_returns::collect_exported_return_shapes;
pub(crate) use receiver_regions::{
    ByteViewParamAccess, FieldBase, ReceiverArrayValidationKind, ReceiverDescriptorTable,
    RegionEnder, region_enders_in_stmts_with_trusted_operations,
};
pub(crate) use receiver_regions::{region_enders_in_expr, region_enders_in_stmts_classified};
pub(crate) use refs::{
    collect_free_ref_ids_in_stmts, collect_let_ids, collect_own_binding_ids,
    collect_ref_ids_in_expr, collect_ref_ids_in_stmts, is_clamp_call,
};
pub(crate) use safepoint_sites::{count_body_nodes, count_safepoint_sites};
pub(crate) use scalar_method_dispatch::{
    ModuleDispatchFacts, collect_module_dispatch_facts, collect_module_dispatch_facts_with,
    for_each_expr_in_stmts, mark_unstable_scalar_method_receivers,
};
pub(crate) use scalar_methods::simple_scalar_method_summary;
pub(crate) use shadow_slots::{
    collect_declared_shadow_slots_in_stmts, collect_shadow_slot_clear_points,
};
pub use spec_abi_sites::exported_append_targets;
pub(crate) use spec_abi_sites::{
    SpecParamRep, SpecTaBinding, StringAppendLocals, callee_demoted_params,
    collect_spec_abi_facts_with, guarded_number_array_param_eligible, reassigned_locals,
    reassigned_locals_and_globals, reassigned_locals_in_module, rebound_locals,
    string_accumulator_locals, utf16_cursor_bindings,
};
pub(crate) use straight_line_stores::count_straight_line_store_sites;
pub(crate) use this_as_value::{
    class_chain_extends_builtin_error, class_chain_has_unmodeled_base, class_uses_this_as_value,
    inlined_constructor,
};

/// Pre-order visit of every statement in `stmts`, descending through nested
/// statement positions. Closure bodies sit inside expressions, so they are
/// separate regions this walk never enters.
fn walk_stmts<'a>(stmts: &'a [Stmt], f: &mut impl FnMut(&'a Stmt)) {
    for s in stmts {
        f(s);
        match s {
            Stmt::If {
                then_branch,
                else_branch,
                ..
            } => {
                walk_stmts(then_branch, f);
                if let Some(eb) = else_branch {
                    walk_stmts(eb, f);
                }
            }
            Stmt::While { body, .. } | Stmt::DoWhile { body, .. } => walk_stmts(body, f),
            Stmt::For { init, body, .. } => {
                if let Some(init) = init {
                    walk_stmts(std::slice::from_ref(init.as_ref()), f);
                }
                walk_stmts(body, f);
            }
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                walk_stmts(body, f);
                if let Some(c) = catch {
                    walk_stmts(&c.body, f);
                }
                if let Some(fin) = finally {
                    walk_stmts(fin, f);
                }
            }
            Stmt::Switch { cases, .. } => {
                for c in cases {
                    walk_stmts(&c.body, f);
                }
            }
            Stmt::Labeled { body, .. } => walk_stmts(std::slice::from_ref(body.as_ref()), f),
            _ => {}
        }
    }
}
