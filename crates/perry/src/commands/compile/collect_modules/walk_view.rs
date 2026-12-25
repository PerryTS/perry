//! The program state a module's collection reads.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use perry_hir::{Module, ModuleKind, PatchedBuiltins, ProtoCensus};
use perry_transform::inline::ProgramGrowth;

use super::super::foreign_native_census;
use super::super::native_files::NativeFiles;
use super::super::resolve::ResolveScope;
use super::super::types::CompilationContext;
use super::assigned_imports::Assigned;
use super::inline_pool::InlinePool;
use crate::commands::compile::{NativeAddonModule, NativeLibraryManifest};

/// What the modules before this one, in walk order, left in the program. The
/// context itself is private: each method is one thing a module's work may
/// depend on.
pub(crate) struct WalkView<'a> {
    ctx: &'a CompilationContext,
}

impl<'a> WalkView<'a> {
    pub(super) fn of(ctx: &'a CompilationContext) -> Self {
        Self { ctx }
    }

    /// The finished modules.
    pub(crate) fn modules(&self) -> &'a BTreeMap<PathBuf, Module> {
        &self.ctx.native_modules
    }

    /// How many modules are collected, for progress reports.
    pub(crate) fn collected(&self) -> usize {
        self.ctx.native_modules.len() + self.ctx.js_modules.len()
    }

    /// The inline candidates of the finished modules, up to date while a
    /// module may take candidates from other modules.
    pub(crate) fn inline_pool(&self) -> &'a InlinePool {
        &self.ctx.inline_pool
    }

    pub(crate) fn loop_copy_growth(&self) -> ProgramGrowth {
        self.ctx.loop_copy_growth
    }

    /// The assigned exports of the finished module at `path`.
    pub(crate) fn assigned_exports(&self, path: &Path) -> Option<&'a Assigned> {
        self.ctx.assigned_exports.get(path)
    }

    pub(crate) fn native_files(&self) -> &'a NativeFiles {
        &self.ctx.native_files
    }

    pub(crate) fn patched_builtins(&self) -> &'a PatchedBuiltins {
        &self.ctx.patched_builtins
    }

    pub(super) fn proto_census(&self) -> &'a ProtoCensus {
        &self.ctx.proto_census
    }

    /// Was a module lowered against the built-in writes known so far?
    pub(crate) fn has_lowered_modules(&self) -> bool {
        self.ctx.patched_builtins_lowered_modules > 0
    }

    pub(crate) fn has_cjs_support_key(&self, key: &String) -> bool {
        self.ctx.cjs_support_keys.contains(key)
    }

    pub(super) fn cjs_support_path(&self) -> Option<&'a PathBuf> {
        self.ctx.cjs_support_path.as_ref()
    }

    // Files an importer named.

    pub(crate) fn is_text_loader_asset(&self, path: &Path) -> bool {
        self.ctx.text_loader_asset_paths.contains(path)
    }

    pub(crate) fn is_file_loader_asset(&self, path: &Path) -> bool {
        self.ctx.file_loader_asset_paths.contains(path)
    }

    pub(crate) fn is_glob_candidate(&self, path: &Path) -> bool {
        self.ctx.glob_candidate_files.contains(path)
    }

    pub(crate) fn aot_discovered_modules(&self) -> &'a HashSet<PathBuf> {
        &self.ctx.aot_discovered_modules
    }

    pub(super) fn embedded_assets(&self) -> &'a [(String, PathBuf)] {
        &self.ctx.embedded_assets
    }

    // How imports resolve.

    pub(super) fn resolve_scope(&self) -> ResolveScope<'a> {
        ResolveScope::of(self.ctx)
    }

    #[allow(clippy::type_complexity)]
    pub(super) fn resolve_cache(
        &self,
    ) -> &'a HashMap<(String, PathBuf), Option<(PathBuf, ModuleKind)>> {
        &self.ctx.resolve_cache
    }

    pub(super) fn solid_client(&self) -> bool {
        self.ctx.solid_client
    }

    pub(crate) fn compile_package_dirs(&self) -> &'a BTreeSet<PathBuf> {
        &self.ctx.compile_package_dirs
    }

    // Native code.

    pub(super) fn native_libraries(&self) -> &'a [NativeLibraryManifest] {
        &self.ctx.native_libraries
    }

    pub(super) fn native_addons(&self) -> &'a BTreeMap<String, NativeAddonModule> {
        &self.ctx.native_addons
    }

    pub(super) fn links_foreign_native_code(&self) -> bool {
        foreign_native_census::links_foreign_native_code(self.ctx)
    }

    pub(crate) fn native_addon_wrapper_roots(&self) -> &'a BTreeSet<PathBuf> {
        &self.ctx.native_addon_wrapper_roots
    }

    /// Roots of the compiled packages already checked for native addons.
    pub(crate) fn checked_native_addon_roots(&self) -> &'a HashSet<PathBuf> {
        &self.ctx.checked_compile_package_native_addon_roots
    }
}
