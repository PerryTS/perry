//! Compile command - compiles TypeScript to native executable

use anyhow::Result;
use rayon::prelude::*;

use crate::OutputFormat;

// Tier 2.1 (v0.5.333): split out self-contained sub-concerns into the
// `compile/` directory. The `compile.rs` orchestrator stays as the
// public API surface; helpers move to focused modules so unrelated
// changes don't churn this file.
mod analysis_cache;
pub(crate) mod android_target;
mod app_intents_build;
mod app_metadata;
mod apple_codesign;
mod apple_info_plist;
mod archive_answers;
mod asset_manifest;
mod asset_modules;
mod audit_manifest;
mod bootstrap;
mod build_cache;
mod bundle_apple;
mod bundle_ios;
mod bundle_macos;
mod cache_files;
mod class_numbering;
mod compile_env;
mod debug_facts_budget;
mod defines;
mod disk_space;
mod lowered_program;
mod module_aliases;
mod module_pool;
mod module_prefixes;
pub(crate) mod sync_program;
// `pub(crate)` so `commands::deps` can reuse `cjs_wrap::detect`'s
// comment/string masker for its source scans (D005) instead of duplicating a
// subtle scanner.
mod c_arenas;
mod cjs_link;
pub(crate) mod cjs_wrap;
mod class_imports;
mod class_tdz;
mod codegen_steps;
mod collect_modules;
mod collect_modules_helpers;
mod component_host;
mod compressed_libs;
mod cteval;
mod dev_memory;
mod dev_session;
mod dynamic_code;
mod dynamic_reach;
mod embed;
mod env_fold;
mod export_demand;
mod facts_memory;
mod fallback_diag;
mod fn_infer;
mod foreign_native_census;
mod gc_effects_sidecar;
mod geisterhand;
mod harmonyos_shim;
mod host_config;
mod host_memory;
mod huge_pages;
mod i18n_emit;
mod import_consts;
mod import_cycles;
mod import_meta_bun_names;
mod incr_verify;
mod init_order;
mod kept_answers;
mod kept_build;
mod kept_digests;
mod layout_bands;
mod library_search;
mod link;
mod loader_sites;
mod lock_scan;
mod lowering_report;
mod module_schedule;
mod module_tdz;
mod native_addon_deps;
mod native_addon_sidecar;
mod native_class_ids;
mod native_files;
mod object_cache;
mod object_staging;
mod optimized_libs;
mod output_path;
mod package_wildcard;
mod parse_cache;
mod pass_results;
mod post_link;
mod precompile_capture;
mod program_facts;
mod reach_report;
mod reachability;
mod require_scan;
mod size_report;
mod solid_config;
mod source_need;
pub(crate) mod target_packages;
mod thread_reach;
mod tiny_program;
mod typed_feedback_profile;
mod update_config;
mod windows_target;
// pub(crate): commands/deps.rs (the `check --check-deps` dependency checker)
// reuses the subpath-imports + tsconfig-paths resolvers for `#` specifiers.
pub(crate) mod resolve;
mod resources;
mod runtime_compat;
mod sandbox_buildrs;
mod strip_dedup;
mod targets;
mod tool_output;
mod wasi_flavour;

/// `--target` and `--wasi-preview` as the compiler reads them, with the alias warning printed.
pub(crate) fn resolve_wasi_target(
    target: Option<String>,
    preview: Option<&str>,
) -> anyhow::Result<Option<String>> {
    let resolved = wasi_flavour::resolve(target, preview)?;
    if let Some(warning) = resolved.warning {
        eprintln!("{warning}");
    }
    Ok(resolved.target)
}
pub mod web_target;
pub mod well_known;
pub(crate) mod widget_build;
use android_target::{android_target, is_android_target};
use app_metadata::rust_target_triple;
pub(crate) use object_staging::remove_current as remove_staged_objects;
// apple_info_plist helpers used through bundle_ios (no direct uses in
// compile.rs anymore now that the iOS bundle code moved out).
pub(crate) use audit_manifest::allowlist_matches;
use bootstrap::{
    admit_open_native_addons, apply_i18n_pass, bundle_extensions_into_ctx, dump_hir_for_debug,
    maybe_init_type_checker, rerun_collect_with_class_field_types, run_native_instance_fixups,
    run_post_collect_preflight,
};
pub(crate) use bootstrap::{debug_knob_env, detach_program, is_debug_build};
pub(crate) use debug_facts_budget::use_dev_budget;
// HarmonyOS ArkTS harvest only exists when the arkts backend is compiled in.
#[cfg(feature = "backend-arkts")]
use bootstrap::harvest_harmonyos_index_ets;
use build_cache::BuildCacheProbe;
use bundle_apple::{bundle_for_tvos, bundle_for_visionos, bundle_for_watchos};
use bundle_ios::{AppBundle, BundleI18n, build_ios_app_bundle};
#[cfg(test)]
use collect_modules::collect_modules;
use harmonyos_shim::emit_harmonyos_arkts_stubs;
use host_config::apply_pkg_and_toml_config;
use i18n_emit::{emit_android_i18n_resources, write_i18n_key_registry};
use init_order::{classify_eager_modules, topo_sort_non_entry_modules};
pub use library_search::find_library;
pub(crate) use library_search::host_target_triple;
use library_search::{
    find_harmonyos_sdk, find_lld_link, find_llvm_tool, find_msvc_lib_exe, find_msvc_lib_paths,
    find_msvc_link_exe, find_perry_windows_sdk, find_runtime_library, find_stdlib_library,
    find_ui_library, find_wasm_host_library, find_windows_archiver, windows_archiver_command,
    windows_default_output_extension, windows_pe_subsystem_flag, windows_subsystem_needs_ui,
};
use link::{LinkInvocation, LinkPlatform, build_and_run_link, keep_link};
pub use lock_scan::collect_native_archives_for_lock;
pub(crate) use lock_scan::run_lock_verify_for_compile;
use native_addon_sidecar::stage_native_addon_sidecar;
pub use object_cache::ObjectCache;
pub use object_cache::{cache_dir_override, resolve_cache_dir};
use object_cache::{compute_object_cache_key, djb2_hash};
use optimized_libs::{OptimizedLibs, build_optimized_libs};
pub(crate) use optimized_libs::{gc_collector_diagnostics_requested, unseen_code_names_builtins};
pub use parse_cache::ParseCache;
use parse_cache::parse_cached;
use post_link::{
    cleanup_intermediates, emit_attestation_sidecar, kept_symbol_table, print_binary_size,
    strip_final_binary, summarize_codegen_cache_stats,
};
pub use resolve::find_perry_workspace_root;
#[cfg(feature = "native-cli")]
pub(crate) use resolve::validate_native_library_manifest_value;
use resolve::{
    cached_resolve_import, compute_module_prefix, declaration_sidecar_for_resolved_import,
    ergonomic_export_alias, extract_compile_package_dir, has_perry_native_library,
    is_declaration_file, is_in_compile_package, is_in_compile_package_dir,
    is_in_perry_native_package, is_js_file, is_recognized_text_asset,
    parse_native_library_manifest, parse_package_specifier, resolve_import_with_context,
};
pub(crate) use runtime_compat::{
    RuntimeLibraryStatus, ensure_runtime_library_compatible, runtime_library_diagnostic,
    runtime_library_status,
};
use size_report::emit_size_report;
use strip_dedup::{
    StdlibEvidence, dedup_native_lib_for_tier3, dedup_runtime_for_tier3, dedup_stdlib_for_tier3,
    dedup_ui_lib_against_linked_libs, localize_bundled_jni_in_stdlib, localize_stdlib_stub_symbols,
    strip_bundled_runtime_from_well_known_lib, strip_bundled_shared_deps_from_well_known_lib,
    strip_duplicate_objects_from_lib_with_evidence, strip_duplicate_objects_from_well_known_lib,
};
use targets::{
    apple_sdk_version, find_visionos_swift_runtime, find_watchos_swift_runtime,
    generate_embedded_js_object, generate_js_bundle,
};
use windows_target::{
    WindowsTargetArch, is_native_windows_target, is_windows_target, windows_target_arch,
};
// Codegen-backend entrypoints (#5422) — only present when their backend feature
// is compiled in. The matching `--target` routing below errors cleanly when a
// backend was built out.
#[cfg(feature = "backend-glance")]
use targets::compile_for_android_widget;
#[cfg(feature = "backend-wasm")]
use targets::compile_for_wasm;
#[cfg(feature = "backend-wear-tiles")]
use targets::compile_for_wearos_tile;
#[cfg(feature = "backend-swiftui")]
use targets::{compile_for_ios_widget, compile_for_watchos_widget};

use super::progress::{ProgressSnapshot, VerboseProgress};

mod types;
pub use types::*;

// Tier (split-large-files): the small standalone helpers and the giant
// `run_with_parse_cache` orchestrator were relocated into sibling modules to
// keep this trunk small. They are re-exported here so existing call paths keep
// resolving.
mod helpers;
mod run_pipeline;

pub use dev_session::{DevSession, compare_units, verify_requested};
pub(crate) use helpers::{
    NativeObjectArtifact, apply_libc_to_target, canonical_class_source_prefix,
    native_object_file_stem, object_cache_project_root, print_deferred_eval_notice,
};
pub use run_pipeline::{run_in_session, run_with_parse_cache};

// `inject_ios_deeplinks`, `inject_google_auth_info_plist`, and
// `lookup_bundle_id_from_info_plist` moved to `apple_info_plist.rs`.
// `rust_target_triple` moved to `app_metadata.rs`.
// `emit_harmonyos_arkts_stubs` moved to `harmonyos_shim.rs`.

// Phase helpers (maybe_init_type_checker, bundle_extensions_into_ctx,
// rerun_collect_with_class_field_types, apply_geisterhand_args) moved
// to compile/bootstrap.rs alongside the newer post-collect preflight
// and native-instance fixup helpers.

pub fn run(
    args: CompileArgs,
    format: OutputFormat,
    use_color: bool,
    verbose: u8,
) -> Result<CompileResult> {
    // Cross-module metadata can require a complete second lowering pass.
    // Retain parsed ASTs through lowering so large source-first graphs do not
    // reread and reparse every module during that pass. The driver releases
    // this batch cache once the final lowering pass is complete.
    let mut parse_cache = ParseCache::for_batch();
    let result = run_with_parse_cache(args, Some(&mut parse_cache), format, use_color, verbose)?;
    // Batch builds retain a parse cache too. Report their object-cache
    // statistics here, as dev does for its separate long-lived parse cache.
    if std::env::var("PERRY_DEV_VERBOSE").ok().as_deref() == Some("1")
        && let Some((hits, misses, _, _)) = result.codegen_cache_stats
    {
        let total = hits + misses;
        if total > 0 {
            eprintln!("  • codegen cache: {hits}/{total} hit ({misses} miss)");
        }
    }
    Ok(result)
}

#[cfg(test)]
mod output_type_tests;

#[cfg(test)]
mod windows_link_tests;

// `app_metadata_tests` moved to `compile/app_metadata.rs`.

// `js_runtime_gate_tests` and `allowlist_tests` moved to
// `compile/audit_manifest.rs` alongside the helpers they cover.

// (allowlist_tests body removed — coverage lives in compile/audit_manifest.rs)

// `collect_native_archives_for_lock`, `for_each_native_library_package`,
// `derive_target_key`, `run_lock_verify_for_compile`, and the
// `lock_integration_tests` module all moved to `compile/lock_scan.rs`.

// (lock_integration_tests body removed — coverage lives in compile/lock_scan.rs)

mod snap_image_emit;
