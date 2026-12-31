//! The settings a module's collection reads.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use super::super::export_demand::Prune;
use super::super::package_wildcard::PackageWildcard;
use super::super::solid_config::JsxMode;
use super::super::types::{CompilationContext, GeneratedAssetModule};
use crate::commands::compile::DefineValue;

/// What is fixed while a walk runs: the program's options, and what an
/// earlier walk found. No [`super::Contribution`] has any of it.
pub(crate) struct WalkConfig<'a> {
    // The program and its platform.
    pub(crate) project_root: &'a Path,
    pub(crate) entry_canonical: Option<&'a PathBuf>,
    pub(crate) cache_root: &'a Path,
    pub(crate) cache_dir: &'a Path,
    pub(crate) bun_platform: bool,
    pub(crate) import_meta_bun_names: bool,
    pub(crate) native_browser_code_type: Option<perry_hir::BrowserCodeType>,
    pub(crate) define: &'a HashMap<String, DefineValue>,
    pub(crate) parsed_defines: &'a perry_parser::defines::Defines,
    pub(crate) solid_jsx: &'a JsxMode,
    pub(crate) debug_symbols: bool,
    pub(crate) copied_frames_named: bool,
    pub(crate) inline_functions: bool,
    pub(crate) tree_shake: bool,

    // What a name leads to.
    pub(crate) bunfs_root: Option<&'a Path>,
    pub(crate) package_aliases: &'a HashMap<String, String>,
    pub(crate) module_file_aliases: &'a BTreeMap<PathBuf, PathBuf>,
    pub(crate) generated_asset_modules: &'a BTreeMap<String, GeneratedAssetModule>,
    pub(crate) file_loader_asset_names: &'a HashMap<PathBuf, String>,

    // Packages, and what each may do.
    pub(crate) compile_packages: &'a HashSet<String>,
    pub(crate) package_wildcard: Option<&'a PackageWildcard>,
    pub(crate) allow_compile_packages: &'a [String],
    pub(crate) allow_native_library: &'a [String],
    pub(crate) allow_dynamic_stdlib_packages: &'a HashSet<String>,
    pub(crate) refuse_dynamic_stdlib_dispatch: bool,
    pub(crate) auto_skipped_node_addon_packages: &'a HashSet<String>,
    pub(crate) native_addon_packages: &'a BTreeSet<String>,
    pub(crate) native_addon_paths: &'a BTreeMap<PathBuf, String>,
    pub(crate) native_addon_wasm: &'a BTreeMap<String, BTreeMap<String, Vec<PathBuf>>>,

    // What is refused, reported, or run at build time.
    pub(crate) strict_eval: bool,
    pub(crate) checks_stdlib_uses: bool,
    pub(crate) permissions: &'a perry_hir::CapabilityPolicy,
    pub(crate) host_package_name: Option<&'a str>,
    pub(crate) strict_unimplemented: bool,
    pub(crate) strict_dynamic_import: bool,
    pub(crate) cjs_require_diagnostics: bool,
    pub(crate) macro_import_stack: &'a [PathBuf],
    pub(crate) precompile_capture: bool,
    pub(crate) precompile_results: &'a HashMap<(String, u32), String>,

    // What the first walk found; empty during it.
    pub(crate) cjs_demanded_exports: &'a BTreeMap<PathBuf, BTreeSet<String>>,
    pub(crate) cjs_wrap_closed: bool,
    pub(crate) cjs_wrap_reloads: bool,
    pub(crate) cross_module_class_field_types: &'a perry_hir::ImportedClassFields,
    pub(crate) cross_module_class_accessors: &'a perry_hir::ImportedClassAccessors,
    pub(crate) export_prunes: Option<&'a BTreeMap<PathBuf, Prune>>,
}

impl<'a> WalkConfig<'a> {
    /// Whether the npm package's own code answers for `package`, not a version
    /// that Perry carries. `compilePackages` decides, except for the watcher:
    /// Perry's facade serves its names until `nativeAddons` approves
    /// `@parcel/watcher` itself, whose code then loads the platform package.
    pub(super) fn npm_package_answers(&self, package: &str) -> bool {
        self.compile_packages.contains(package)
            && (!package.starts_with("@parcel/watcher") || self.watcher_original(package))
    }

    /// The same for a `require`d name. Perry's own version of the package is
    /// then not linked. A builtin of Node wins over a package of its name.
    pub(super) fn npm_package_answers_require(&self, specifier: &str) -> bool {
        !perry_hir::is_node_builtin_module(specifier)
            && self.npm_package_answers(
                &crate::commands::compile::resolve::parse_package_specifier(specifier).0,
            )
    }

    fn watcher_original(&self, package: &str) -> bool {
        package == "@parcel/watcher" && self.native_addon_packages.contains(package)
    }

    pub(crate) fn of(ctx: &'a CompilationContext) -> Self {
        Self {
            project_root: &ctx.project_root,
            entry_canonical: ctx.entry_canonical.as_ref(),
            cache_root: &ctx.cache_root,
            cache_dir: &ctx.cache_dir,
            bun_platform: ctx.bun_platform,
            import_meta_bun_names: ctx.import_meta_bun_names,
            native_browser_code_type: ctx.native_browser_code_type,
            define: &ctx.define,
            parsed_defines: &ctx.parsed_defines,
            solid_jsx: &ctx.solid_jsx,
            debug_symbols: ctx.debug_symbols,
            copied_frames_named: ctx.copied_frames_named,
            inline_functions: ctx.inline_functions,
            tree_shake: ctx.tree_shake,
            bunfs_root: ctx.bunfs_root.as_deref(),
            package_aliases: &ctx.package_aliases,
            module_file_aliases: &ctx.module_file_aliases,
            generated_asset_modules: &ctx.generated_asset_modules,
            file_loader_asset_names: &ctx.file_loader_asset_names,
            compile_packages: &ctx.compile_packages,
            package_wildcard: ctx.package_wildcard.as_ref(),
            allow_compile_packages: &ctx.allow_compile_packages,
            allow_native_library: &ctx.allow_native_library,
            allow_dynamic_stdlib_packages: &ctx.allow_dynamic_stdlib_packages,
            refuse_dynamic_stdlib_dispatch: ctx.refuse_dynamic_stdlib_dispatch,
            auto_skipped_node_addon_packages: &ctx.auto_skipped_node_addon_packages,
            native_addon_packages: &ctx.native_addon_packages,
            native_addon_paths: &ctx.native_addon_paths,
            native_addon_wasm: &ctx.native_addon_wasm,
            strict_eval: ctx.strict_eval,
            checks_stdlib_uses: ctx.checks_stdlib_uses(),
            permissions: &ctx.permissions,
            host_package_name: ctx.host_package_name.as_deref(),
            strict_unimplemented: ctx.strict_unimplemented,
            strict_dynamic_import: ctx.strict_dynamic_import,
            cjs_require_diagnostics: ctx.cjs_require_diagnostics,
            macro_import_stack: &ctx.macro_import_stack,
            precompile_capture: ctx.precompile_capture,
            precompile_results: &ctx.precompile_results,
            cjs_demanded_exports: &ctx.cjs_demanded_exports,
            cjs_wrap_closed: ctx.cjs_wrap_closed,
            cjs_wrap_reloads: ctx.cjs_wrap_reloads,
            cross_module_class_field_types: &ctx.cross_module_class_field_types,
            cross_module_class_accessors: &ctx.cross_module_class_accessors,
            export_prunes: ctx.export_demand.plan.as_ref(),
        }
    }
}
