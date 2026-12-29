//! Type analysis helpers for expression codegen.
//!
//! Pure predicates and type refinement that don't emit IR themselves.
//! Used by `expr.rs`, `lower_call.rs`, `lower_string_method.rs`,
//! `lower_conditional.rs`, and `stmt.rs`.

#[cfg(test)]
pub(crate) use crate::type_analysis_facts::{
    CodegenTypeFacts, hir_inferred_refinable_type_from_facts,
    hir_inferred_refinable_type_from_locals, hir_inferred_static_type_from_locals,
};
#[cfg(test)]
use perry_hir::Expr;
#[cfg(test)]
use perry_hir::types::Type as HirType;

// Class-field layout / declared-type resolution lives in a sibling module
// (file-size gate). Re-exported here so existing `type_analysis::*` call
// sites keep resolving, and brought into scope for local callers.
pub(crate) use crate::type_analysis_class_fields::{
    class_field_declared_type, class_field_global_index, class_field_slot,
};

// The body of this module was split into topical sub-modules to keep each
// file under the size gate. The split is a pure code move — every item is
// re-exported below so existing `crate::type_analysis::*` call sites keep
// resolving unchanged.
mod numeric;
mod pod;
mod predicates;
mod refine;
mod strings;

pub(crate) use numeric::{
    expr_produces_canonical_raw_f64, is_bigint_expr, is_bool_expr, is_declared_number_expr,
    is_integer_valued_expr, is_literal_number_selection, is_numeric_expr, is_provably_not_bigint,
    iterator_record_primitive_type, local_is_number,
};
pub(crate) use pod::{
    add_operands_have_pod_materialization_hazard,
    expr_may_return_boxed_value_from_raw_f64_fallback, expression_has_numeric_length,
    is_fixed_width_buffer_numeric_read, is_numeric_typed_array_class, is_typed_array_class,
    is_typed_array_expr, numeric_proof_is_declared_only, pod_record_field_is_numeric,
    scalar_replaced_array_element_is_raw_f64, scalar_replaced_field_is_number,
    scalar_replaced_field_is_raw_f64, scalar_replaced_field_raw_f64_store_state,
};
pub(crate) use predicates::{
    is_array_expr, is_array_type, is_native_module_dynamic_index, is_plain_array_expr,
    is_promise_expr, receiver_class_name, receiver_is_error_type, static_type_of,
};
// Re-exported so the `#[cfg(test)] mod tests` (which reaches trunk items via
// `super::*`) can keep calling `tuple_index_literal` directly.
#[cfg(test)]
pub(crate) use predicates::tuple_index_literal;
#[cfg(test)]
pub(crate) use refine::is_imported_native_constructor_class;
pub(crate) use refine::{
    compute_auto_captures, compute_auto_captures_with_globals, crypto_digest_call_result,
    declared_array_property_claim, is_global_constructor_expr,
    is_process_namespace_version_property, proven_type_from_init, refine_type_from_init,
};
pub(crate) use strings::{
    class_name_extends_url_search_params, is_claimed_string_key, is_declared_map_expr,
    is_declared_string_expr, is_definitely_string_expr, is_map_expr, is_readonly_set_expr,
    is_set_expr, is_string_claim, is_string_expr, is_url_search_params_expr,
    is_url_search_params_subclass_expr, map_static_type_args, reads_as_string,
    set_static_type_args, string_proof_is_declared_only, string_value_is_runtime_guaranteed,
};

#[cfg(test)]
#[path = "type_analysis_tests.rs"]
mod tests;
