//! AST to HIR lowering
//!
//! Converts SWC's TypeScript AST into our HIR representation.
//!
//! This file is the orientation entry point for the `lower` module. The
//! actual lowering logic lives in topical sibling files:
//!
//! - `lowering_context.rs` — the `LoweringContext` struct (state shared
//!   across every AST → HIR pass).
//! - `lower_module_fn.rs` — the seven `lower_module*` public entry
//!   points that drive a whole-module conversion.
//! - `lower_expr.rs` — `lower_expr`, `lower_expr_assignment`, and the
//!   `Text` reactive-template desugar (the smaller inline arms; larger
//!   variants delegate to `expr_*` siblings).
//! - `array_fold.rs` — `try_fold_array_method_call` plus the
//!   `is_known_*_static_method` recognisers driving the `typeof` fold.
//! - `typed_parse.rs` — `JSON.parse<T>` source-order / structural type
//!   helpers consumed by `expr_call/*`.
//!
//! Older extractions (`context.rs`, `stmt.rs`, `module_decl.rs`,
//! `misc.rs`, `pre_scan.rs`, `closure_analysis.rs`, `decorators.rs`,
//! `template.rs`, `widget_decl.rs`, plus the `expr_*` arm splits) sit
//! alongside as direct submodules and re-export through this hub.

// Tier 2.3 (v0.5.337-338): incremental extraction of `lower_expr` arms
// into `lower/expr_*.rs` sub-modules. Same pattern as Tier 2.1
// (compile.rs split) and 2.2 (ui_styling extracted from lower_call.rs).
//
// - `expr_misc.rs` (v0.5.337): 8 small variants (Cond, Await,
//   SuperProp, Update, Tpl, Seq, MetaProp, Yield).
// - `expr_function.rs` (v0.5.338): Arrow + Fn expression closures,
//   sharing the closure-capture analysis helper.
// - `expr_object.rs` (v0.5.338): Object literal lowering (479 LOC,
//   the largest single arm extracted so far).
// - `expr_member.rs` / `expr_assign.rs` / `expr_new.rs` (v0.5.339):
//   property access, assignment, and `new C()` constructor calls.
pub(crate) mod ambient;
pub(crate) mod builder_fold;
mod context;
mod context_new;
pub(crate) use context::perry_ui_factory_returns_handle;
pub(crate) mod call_site_text;
pub(crate) mod class_capture_scope;
pub(crate) mod expr_assign;
mod expr_call;
pub(crate) use expr_call::math_intrinsic;
pub(crate) mod expr_function;
pub(crate) mod native_factory;
pub(crate) use expr_function::{capture_function_source, capture_native_function_source};
mod expr_member;
#[cfg(feature = "native-frontend-host")]
mod native_compiled_module;
#[cfg(feature = "native-frontend-host")]
mod native_host;

/// Constructor names whose values come from the actual browser realm.
pub fn native_frontend_host_constructor_name(name: &str) -> bool {
    #[cfg(feature = "native-frontend-host")]
    {
        native_host::constructor_name(name)
    }
    #[cfg(not(feature = "native-frontend-host"))]
    {
        let _ = name;
        false
    }
}

pub(crate) use expr_new::written_global::constructs_written_global;

/// `new <callee>` constructs with the host realm's constructor
/// ([`native_host::host_constructs`]); never without a native host.
pub(crate) fn native_host_constructs(ctx: &LoweringContext, callee: &swc_ecma_ast::Expr) -> bool {
    #[cfg(feature = "native-frontend-host")]
    {
        native_host::host_constructs(ctx, expr_new::peel_new_callee(callee))
    }
    #[cfg(not(feature = "native-frontend-host"))]
    {
        let _ = (ctx, callee);
        false
    }
}

/// `new <callee>` builds a host Web object with no Perry brand
/// ([`native_host::host_builds_web_object`]); never without a native host.
pub(crate) fn native_host_builds_web_object(
    ctx: &LoweringContext,
    callee: &swc_ecma_ast::Expr,
) -> bool {
    #[cfg(feature = "native-frontend-host")]
    {
        native_host::host_builds_web_object(ctx, expr_new::peel_new_callee(callee))
    }
    #[cfg(not(feature = "native-frontend-host"))]
    {
        let _ = (ctx, callee);
        false
    }
}

pub use expr_member::is_native_dispatch_member;
pub(crate) use expr_member::{
    PRIV_OP_READ, PRIV_OP_WRITE, is_classic_stream_getter_name, is_fetch_response_getter_name,
    is_http_incoming_message_runtime_property_name, is_http_server_response_runtime_property_name,
    private_storage_property, unwrap_transparent, wrap_private_guard,
};
mod expr_misc;
mod import_meta_bun_names;
pub(crate) use expr_misc::drop_super_value;
pub use import_meta_bun_names::{set_import_meta_bun_names, take_import_meta_bun_names_missed};
/// The Web constructors exported by node:buffer and the argument index
/// of their options dictionary. A bare global is a live property read,
/// while a resolved module export holds the intrinsic.
pub fn buffer_constructor_options_index(name: &str) -> Option<usize> {
    match name {
        "Blob" => Some(1),
        "File" => Some(2),
        _ => None,
    }
}

mod expr_new;
mod expr_new_builtins;
mod expr_object;
mod stmt;
mod unimpl_hints;
pub(crate) use stmt::*;
mod collection_items;
pub(crate) use collection_items::collection_binding_types;
mod for_head;
pub(crate) use for_head::{
    for_await_head_binding_stmts, for_head_binding_stmts, guard_for_in_body, new_map_type,
    predefine_for_head, resolve_for_of_iterable_type,
};
pub(crate) mod for_of_guard;
pub(crate) use for_of_guard::{lower_body_literal_for_of, lower_stmt_for_of};
pub(crate) mod stmt_loops;
pub(crate) use stmt_loops::{
    async_iterator_close_driver, iterator_next_method_call, iterator_step_call,
    lazy_iter_for_stmts, lazy_or_index_elem, lower_stmt_for_in, record_iterator_loop_label,
    wrap_lazy_for_of_body_close_on_throw,
};
mod module_decl;
pub(crate) use module_decl::*;
mod misc;
pub(crate) use misc::*;
mod pre_scan;
pub(crate) use pre_scan::*;
mod closure_analysis;
mod const_fold_fn;
pub(crate) mod dead_zone;
mod enum_image;
mod eval_super_scan;
pub(crate) mod fn_ctor_env;
mod generator_bindings;
mod global_eval_hoist;
mod run_once;
mod top_level_receiver;
pub use run_once::class_names as run_once_class_names;
pub use top_level_receiver::{CJS_THIS, TopLevelThis, top_level_receiver_uses, top_level_this};
mod capture_census;
mod definition_closures;
mod late_capture_cells;
mod loop_head_cells;
pub(crate) mod shared_mutable_capture;
pub use shared_mutable_capture::receiver_local_call;
pub(crate) mod type_widening;
pub(crate) mod unrebound_params;
pub(crate) use closure_analysis::*;
mod decorators;
pub(crate) use decorators::*;
pub use decorators::{installs_reflect_metadata, prepend_reflect_metadata_install};
mod template;
pub(crate) use template::*;
mod tool_decl;
pub(crate) use tool_decl::{
    is_tools_annotation, lower_tool_decl, pre_register_tools_import, tool_registrations,
};
mod widget_decl;
pub(crate) use widget_decl::*;

// Topical siblings of this module. Each is re-exported by *explicit name*
// rather than via `use foo::*;` glob — globs don't always propagate
// transitively when downstream files reach into `crate::lower::Name`,
// so spelling them out keeps the public-and-internal API stable.
mod jump_targets;
pub(crate) use jump_targets::{JumpFrameKind, jump_frame_kind, label_lowered_loop};
mod lowering_context;
pub(crate) use lowering_context::{
    ClassExprCaptures, DeferredNamedImport, FuncDefaults, LoweringContext, MixinFn, PrivKind,
    PrivMember, PrivateScope, WithEnvFrame,
};

mod locals;
pub(crate) mod property_array_hoist;
pub(crate) use locals::Locals;

mod typed_parse;
pub(crate) use typed_parse::{extract_typed_parse_source_order, resolve_typed_parse_ty};

mod array_fold;
pub(crate) use array_fold::{is_known_array_prototype_method, try_fold_array_method_call};

pub mod class_tdz;
mod lower_module_fn;
pub(crate) mod module_assigned_bindings;
mod module_strict;
pub mod module_tdz;
pub use lower_module_fn::{
    LowerOptions, lower_module, lower_module_full, lower_module_full_with_class_ids,
    lower_module_with_class_id, lower_module_with_class_id_and_types,
    lower_module_with_class_id_types_and_seed,
};
pub(crate) use module_strict::{
    is_sloppy_commonjs_wrap_import, module_has_module_goal, module_has_strict_mode,
};

mod lower_expr;
pub(crate) use lower_expr::{
    lower_expr, lower_expr_assignment, strict_global_assign_existing_or_throw,
    throw_reference_error_expr, try_desugar_reactive_text, unresolved_global_get_expr,
    with_set_fallback_for_ident,
};

// Re-export extracted module functions
pub(crate) use crate::analysis::*;
pub(crate) use crate::destructuring::*;
pub(crate) use crate::jsx::*;
pub(crate) use crate::lower_decl::*;
pub(crate) use crate::lower_patterns::*;
pub(crate) use crate::lower_types::*;

#[cfg(test)]
mod builtin_alias_dead_zone_tests;
#[cfg(test)]
mod builtin_proto_alias_tests;
#[cfg(test)]
mod bun_sql_tests;
#[cfg(test)]
mod collection_items_tests;
#[cfg(test)]
mod compound_assign_temp_type_tests;
#[cfg(test)]
mod error_cause_literal_tests;
#[cfg(test)]
mod for_multi_decl_tests;
#[cfg(test)]
mod for_of_counter_tests;
#[cfg(test)]
mod late_assigned_client_request_tests;
#[cfg(test)]
mod module_lexical_ids_tests;
#[cfg(test)]
mod new_builtin_class_dead_zone_tests;
#[cfg(test)]
mod optional_delete_tests;
#[cfg(test)]
mod param_prologue_tests;
#[cfg(test)]
mod proxy_binding_tests;
#[cfg(test)]
mod reflect_metadata_install_tests;
#[cfg(test)]
mod shim_named_import_tests;
#[cfg(test)]
mod suspending_destructuring_tests;
#[cfg(test)]
mod suspending_spread_tests;
#[cfg(test)]
mod tests;
mod this_field_loop_tests;
#[cfg(all(test, not(feature = "native-frontend-host")))]
mod url_brand_default_tests;

#[cfg(test)]
mod iterator_step_tests;

#[cfg(test)]
mod typed_for_of_admission_tests;

#[cfg(test)]
mod wtf8_key_tests;

mod class_names_outside;
pub(crate) mod dynamic_eval;
mod early_class_use;
mod type_only_names;

#[cfg(feature = "native-frontend-host")]
mod native_script_completion;
pub(crate) mod with_vars;
