//! High-level Intermediate Representation (HIR) for Perry
//!
//! The HIR is a typed, simplified representation of TypeScript code
//! that is easier to analyze and transform than the raw AST.

pub mod analysis;
// For the crates that transform a module and do not know the parser.
pub use perry_parser::say;
pub mod audit;
pub mod cap_fields;
pub mod capability;
mod class_accessors;
mod class_ids;
pub mod crypto_chain;
pub mod deferral;
pub mod descriptor;
pub(crate) mod destructuring;
pub mod dynamic_import;
pub mod egress;
pub mod emitted_closures;
pub use emitted_closures::{emitted_closures, shared_capture_bindings};
pub(crate) mod enums;
pub mod error;
pub mod eval_classifier;
pub mod eval_refusal;
pub mod fn_proto;
pub mod folded_call;
pub mod fx;
pub mod imported_globals;
pub mod ir;
pub mod js_transform;
pub(crate) mod jsx;
pub mod lexical_frames;
pub mod lockdown;
pub mod lower;
pub(crate) mod lower_decl;
pub(crate) mod lower_patterns;
pub(crate) mod lower_types;
pub mod lowering_notes;
mod module_map;
pub mod monomorph;
pub mod native_mode;
pub mod native_profile;
mod number;
pub use lower_decl::super_arrow_this::{
    arrow_super_cell, arrow_super_cell_read, arrow_super_cell_store, calls_super,
};
pub use number::js_number_to_string;

/// Whether `path` is TypeScript source, whose import specifiers that name only
/// a type are elided (bind nothing). A JavaScript module binds every specifier.
pub fn is_typescript_source(path: &std::path::Path) -> bool {
    matches!(
        path.extension().and_then(|ext| ext.to_str()),
        Some("ts" | "tsx" | "mts" | "cts")
    )
}
pub mod builtin_write_flag;
pub mod compile_settings;
pub mod fact_flags;
pub mod namespace_pairs;
pub mod patched_builtins;
pub mod private_names;
pub mod proto_key;
pub mod solid_jsx;
pub mod source_positions;
pub mod source_remap;
pub mod stable_hash;
pub mod tdz_check;
pub mod trunc_writes;
pub mod type_alias_resolve;
pub mod types;
pub mod walker;

pub use analysis::is_builtin_function;
pub use analysis::{
    HirTypeEnv, HirTypeFacts, collect_local_refs_expr, collect_local_refs_stmt,
    expr_is_shape_barrier, infer_expr_type, infer_refinable_expr_type,
};
pub use audit::{AuditManifest, ModuleAudit, audit_module};
pub use capability::{
    CapabilityPolicy, CapabilityViolation, audit_capabilities_of_uses, audit_module_capabilities,
    is_limited,
};
pub use class_accessors::{
    ClassAccessorNames, ImportedClassAccessors, ImportedClassFields, install_imported_classes,
};
pub use class_ids::{CLASS_ID_END, ClassIds, ModuleClassIds, NamedClass, TakenClassIds};
pub use deferral::{DeferredRefusal, arm_deferral_sink, disarm_deferral_sink, try_defer_refusal};
pub use dynamic_import::{
    DYNAMIC_IMPORT_PATH_CAP, ExportBindings, FlatExport, Resolution, WorkerUrl,
    collect_dynamic_import_local_candidate_literals, collect_dynamic_import_param_literals,
    collect_module_const_locals, detect_top_level_await, dynamic_import_glob_pattern,
    flatten_exports, for_each_dynamic_import, for_each_dynamic_import_mut, for_each_module_expr,
    for_each_worker_new, for_each_worker_new_mut, import_url_address, local_definitions,
    module_uses_worker_threads, resolve_import_path, resolve_import_path_with_consts,
    resolve_import_path_with_consts_and_params, resolve_import_path_with_context,
    resolve_worker_eval_source, resolve_worker_path, worker_url_literals,
};
pub use egress::{EgressRefusalReason, EgressViolation, audit_egress_of_uses, audit_module_egress};
pub use enums::fix_imported_enums;
pub use eval_classifier::{
    DeferredEvalSite, EvalBucket, EvalClassification, EvalDecision, EvalSurface,
    UNIMPLEMENTED_API_KIND, URL_IMPORT_KIND, UnimplementedDecision, check_unimplemented_api,
    classify as classify_eval_surface, defer_url_imports_of, has_deferred_dynamic_code_sites,
    interpreted_source_sites, location_string, note_dynamic_function_reachable,
    record_deferred_aot_site, record_url_import, set_eval_strict_mode,
    set_unimplemented_strict_mode, take_deferred_eval_sites,
};
pub use ir::*;
pub use js_transform::{
    ExportedNativeInstance, fix_cross_module_native_instances, fix_local_native_instances,
    transform_js_imports,
};
pub use lockdown::{LockdownViolation, audit_lockdown_of_uses, audit_module_lockdown};
pub use lower::{
    LowerOptions, installs_reflect_metadata, lower_module, lower_module_full,
    lower_module_full_with_class_ids, lower_module_with_class_id,
    lower_module_with_class_id_and_types, lower_module_with_class_id_types_and_seed,
    prepend_reflect_metadata_install,
};
pub use module_map::ModuleMap;
pub use monomorph::{monomorphize_module, monomorphize_modules, monomorphize_program};
pub use native_profile::exported_native_pod_abi;
pub use patched_builtins::proto_census::{
    ProtoCensus, install_lowering_census as install_lowering_proto_census,
    install_lowering_census_linked as install_lowering_proto_census_linked,
    installed_lowering_census as installed_lowering_proto_census, scan_module as scan_proto_census,
};
pub use patched_builtins::{
    PatchedBuiltins, clear_patched_builtins, patched_prototype_methods,
    scan_module as scan_patched_builtins, set_patched_builtins,
};
pub use type_alias_resolve::{AliasDef, AliasTable, resolve_type_aliases_in_module};

pub mod collection_items;
mod iterator_record;
mod statement_lists;

pub mod dynamic_code;
pub mod method_call;
pub mod realm_reach;
pub mod static_dynamic_code;
pub mod stdio_reach;
pub mod stdlib_reach;
pub mod text_marks;

pub use perry_runtime_manifest::realm as realm_manifest;
/// Browser compilation reads realm globals through the native host.
pub const NATIVE_FRONTEND_HOST: bool = cfg!(feature = "native-frontend-host");
pub use lower::native_frontend_host_constructor_name;

/// A compiler process lowers modules on multiple threads. Freeze the provider
/// before routing so every consumer, including cache keys, sees one decision.
pub fn bs3_owner() -> bool {
    static OWNER: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *OWNER.get_or_init(|| std::env::var("PERRY_BS3_OWNER").as_deref() == Ok("1"))
}

/// Whether the CommonJS `module.exports` of this native package is a function
/// with members of its own, so that a default import and a `require` bind the
/// function and not a namespace object.
pub fn is_callable_package(module: &str) -> bool {
    module == "sharp"
}

pub fn is_bs3_owner(module: &str) -> bool {
    module == "better-sqlite3" && bs3_owner()
}
