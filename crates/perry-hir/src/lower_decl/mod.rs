//! Declaration lowering.
//!
//! Split from a single 5,557-line file into topical sub-modules in
//! v0.5.1019 to satisfy the file-size CI gate. mod.rs is a re-export
//! hub — public-API shape (`crate::lower_decl::*`) is preserved exactly.
//!
//! Contains functions for lowering function declarations, class declarations,
//! enum declarations, interface declarations, type alias declarations,
//! constructors, class methods, getters, setters, and class properties.

mod block;
mod body_stmt;
mod class_captures;
mod class_computed;
mod class_decl;
pub(crate) mod class_field_assign;
mod class_members;
mod class_validation;
pub(crate) mod constant_member_keys;
mod enum_decl;
mod fn_decl;
mod helpers;
mod interface_decl;
mod lexical_block;
pub(crate) mod outer_private_names;
mod private_members;
mod repeated_member_keys;
mod static_init;
pub(crate) mod super_arrow_this;
mod switch_stmt;
mod type_alias;
mod typeof_narrow;
pub(crate) mod unobservable_private_statics;

// Explicit named re-exports — glob `pub use foo::*` doesn't transitively
// expose names through an outer `pub(crate) use crate::lower_decl::*;`
// (the consumer at `crate::lower::*` would otherwise see nothing). Keep
// this list in sync with each sibling's `pub fn` declarations.
pub(crate) use block::{
    cic_function, cic_pat, cic_stmt, collect_annexb_block_fn_decl_names,
    collect_lexical_decl_names, collect_pat_forward_idents, collect_var_binding_names_from_pat,
    collect_var_binding_names_from_stmt, compute_prealloc_for_hoisted_closures,
    direct_lexical_idents, early_reached_decls, enter_class_rename_scope,
    enter_forward_class_scope, exit_class_rename_scope, exit_forward_class_scope, hidden_name,
    is_hidden_pending_binding, lower_block_stmt_scoped, lower_fn_body_block_stmt,
    lower_stmts_using_aware, pre_register_forward_captured_lets, pre_register_forward_params,
    rebind_nested_forward_scope_lets, register_switch_case_tdz_lets, separate_vars_from_parameters,
    take_forward_class_binding, with_pending_forward_class_bindings_hidden,
};
pub(crate) use body_stmt::gen_capture_scan::forward_referenced_nested_generators;
pub(crate) use body_stmt::{
    find_native_return_in_stmts, finish_for_with_property_array_hoist, lower_body_stmt,
    returned_native_instance,
};
pub(crate) use class_captures::{
    CaptureDefinition, ClassHeritage, ClassMembers, append_new_args_in_declaring_body,
    synthesize_class_captures,
};
pub(crate) use class_computed::fresh_class_static_init_order;
pub(crate) use class_computed::prepare_ordered_class_computed_names;
pub(crate) use class_decl::{
    annotate_cjs_class_ref, fresh_class_decl_self_binding, guard_shared_first_capture_snapshot,
    guard_shared_first_new, guard_shared_first_static_call, guard_shared_first_static_get,
    lower_class_decl, lower_class_from_ast, lower_class_heritage_expr,
};
pub(crate) use class_members::{
    lower_class_method, lower_class_method_with_name, lower_class_prop, lower_constructor,
    lower_getter_method, lower_getter_method_with_name, lower_setter_method,
    lower_setter_method_with_name, lower_static_block_body,
};
pub(crate) use class_validation::{
    validate_class_element_early_errors, validate_legacy_decorator_surface,
};
pub(crate) use enum_decl::{
    compute_enum_members, enum_runtime_object, enum_value_binding, lower_enum_decl,
};
pub(crate) use fn_decl::lower_fn_decl;
pub(crate) use helpers::{
    WellKnownComputedMethod, append_synthetic_arguments_param, body_has_use_strict,
    body_uses_arguments, collect_let_decls_in_stmt, expr_uses_arguments,
    for_head_first_decl_keeps_init_slot, is_inspect_custom_key, is_symbol_iterator_key,
    literal_computed_key, lower_well_known_computed_method, mapped_argument_parameter_ids,
    param_pat_uses_arguments, params_are_simple_arguments_list, params_use_arguments,
    prepend_param_prologue, symbol_well_known_key, with_static_member_context,
};
pub(crate) use interface_decl::{
    enter_interface_scope, exit_interface_scope, lower_interface_decl,
};
pub(crate) use lexical_block::{lower_bare_block_stmt, lower_control_body_stmt};
pub(crate) use private_members::{
    build_private_scope, lower_private_getter, lower_private_method, lower_private_prop,
    lower_private_setter,
};
pub(crate) use static_init::{
    build_interleaved_static_init_stmts_after_computed_names,
    computed_field_key_initializers_with_order, define_static_over_accessor,
    static_accessor_can_own,
};
pub(crate) use switch_stmt::lower_switch_stmt;
pub(crate) use type_alias::lower_type_alias_decl;

mod class_home;
