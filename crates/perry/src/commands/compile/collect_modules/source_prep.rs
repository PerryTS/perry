//! Module source preparation, and running it ahead of the module walk.
//!
//! Preparing a module's source (read, CommonJS wrap, static-require
//! transform and the scans over the result) is a pure function of the file's
//! path, its bytes on disk and settings fixed before the walk starts. It is
//! most of the front end's time on CommonJS-heavy programs, yet the walk
//! needs each result only when it reaches that module. So worker threads
//! prepare the modules the walk has discovered (and modules they guess it
//! will discover) while the walk lowers earlier ones, and the walk consumes
//! the results strictly in its own order.
//!
//! Output does not depend on the workers: the walk thread and a worker call
//! the same [`prepare_plain`] with the same inputs, and the walk checks that a
//! worker's result was prepared for the classification the walk itself
//! computes for that module, recomputing inline otherwise. Workers never
//! touch the compilation context. Every effect on it, every error and every
//! diagnostic line is carried in the result and applied or printed by the
//! walk when it consumes the module, so they keep the walk's order.
//!
//! A compile walks the module graph twice (the second walk lowers against
//! the class field types the first one found), and the second walk prepares
//! the same files with the same settings. So the first walk returns the
//! sources it prepared, as [`PreparedSources`], and the second takes them as
//! an input ([`WalkSources`]) and uses each one prepared for the settings
//! and classification it computes itself, preparing the rest as usual.

use perry_parser::reads::{self, AskPath, Evidence};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

use anyhow::{Result, anyhow};

use super::super::cjs_wrap::{
    dead_branches::BranchDefines, extract_builtin_name_literals, extract_loader_call_specifiers,
    extract_require_specifiers, is_commonjs_file, wrap_commonjs_with_addon_paths,
};
use super::super::package_wildcard::{PackageWildcard, RequirePackages};
use super::super::{
    CompilationContext, DefineValue, is_declaration_file, is_in_compile_package,
    is_in_compile_package_dir, is_in_perry_native_package, is_js_file, is_recognized_text_asset,
};
use super::ModuleWalk;
use super::import_helpers::collect_js_module_imports;
use super::import_meta_require::{import_meta_require_may_apply, name_created_requires};
use super::json_module::synthesize_json_module;
use super::node_specifier_literals;
use super::static_require_transform::transform_static_literal_requires_with_bunfs;
use super::walk_config::WalkConfig;
use super::wasm_asset::is_wasm_asset;

/// Classification inputs of one module. Importers can extend the last two
/// while the walk runs.
pub(super) struct RouteInputs<'a> {
    pub(super) bunfs_root: Option<&'a Path>,
    pub(super) compile_packages: &'a HashSet<String>,
    pub(super) is_aot_discovered: bool,
    pub(super) is_in_compile_package_dir: bool,
}

impl<'a> RouteInputs<'a> {
    pub(super) fn of(unit: &ModuleWalk<'a>, canonical: &Path) -> Self {
        Self {
            bunfs_root: unit.config.bunfs_root,
            compile_packages: unit.config.compile_packages,
            is_aot_discovered: unit.view.is_aot_discovered(canonical),
            is_in_compile_package_dir: unit.view.is_in_compile_package_dir(canonical),
        }
    }
}

/// How the walk routes a module.
pub(super) struct Route {
    pub(super) is_in_node_modules: bool,
    pub(super) is_perry_native: bool,
    pub(super) is_in_compiled_pkg: bool,
    pub(super) should_use_js_runtime: bool,
}

pub(super) fn route(canonical: &Path, inputs: &RouteInputs) -> Route {
    // Match a real `node_modules/` directory COMPONENT, not a substring: a
    // file whose NAME contains "node_modules" (e.g. turbopack's bundled chunks
    // `.next/server/chunks/ssr/node_modules_next_dist_…._.js`) is NOT in
    // node_modules and must compile natively, not get force-routed to the
    // (removed) JS runtime. (Next.js wall 54.)
    let is_in_node_modules = canonical
        .components()
        .any(|c| c.as_os_str() == "node_modules");
    let is_perry_native = is_in_node_modules && is_in_perry_native_package(canonical);
    // `--bunfs-root` describes source extracted from a self-contained Bun
    // executable. Compile every module below that opted-in tree natively,
    // including paths with a `node_modules` component; otherwise Perry's
    // ordinary dependency classification can route those mapped modules to
    // the removed JS fallback despite the resolver selecting NativeCompiled.
    let is_in_bunfs_root = inputs
        .bunfs_root
        .is_some_and(|root| canonical.starts_with(root));
    let is_in_compiled_pkg = is_in_bunfs_root
        || inputs.is_aot_discovered
        || (is_in_node_modules && is_in_compile_package(canonical, inputs.compile_packages))
        // Excludes nested node_modules/ inside the compiled package (e.g.,
        // @solana/web3.js/node_modules/bs58/ is NOT part of @solana/web3.js).
        || inputs.is_in_compile_package_dir
        // A file whose canonical path resolves to inside a perry.nativeLibrary package
        // but is NOT under any node_modules/ component (i.e., reached via a file: dep
        // that places the package inside the project root, as in #209 "file:./vendor/bloom/")
        // must still be compiled natively, not handed to the JS runtime.
        // Guard with !is_in_node_modules so this branch never fires for the standard
        // node_modules/<pkg> paths that already have their own handling
        // (is_perry_native above).
        || (!is_in_node_modules && is_in_perry_native_package(canonical));
    // #668 / node-core (#800): a *user* `.js`/`.cjs`/`.mjs` file (entry or a
    // project source, i.e. NOT under node_modules) is fed through the native
    // AOT pipeline like a `.ts` file rather than treated as a JS module. The
    // extension is not the signal — content is: most plain `.js` is valid
    // TypeScript-subset, and CommonJS shapes (`require(...)`, `module.exports`)
    // are rewritten to ESM by `cjs_wrap`, the same translation already trusted
    // for `compilePackages` targets. node_modules `.js` keeps the JS-module
    // classification (post-#1696 there is no V8 fallback, so it surfaces as an
    // unsupported-module error rather than silently running).
    let should_use_js_runtime =
        (is_js_file(canonical) && !is_in_compiled_pkg && is_in_node_modules)
            || is_declaration_file(canonical);
    Route {
        is_in_node_modules,
        is_perry_native,
        is_in_compiled_pkg,
        should_use_js_runtime,
    }
}

/// The settings source preparation reads. All are fixed before the walk.
pub(super) struct PrepInputs<'a> {
    pub(super) project_root: &'a Path,
    pub(super) target: Option<&'a str>,
    pub(super) compile_packages: &'a HashSet<String>,
    pub(super) package_wildcard: Option<&'a PackageWildcard>,
    pub(super) watcher_original: bool,
    pub(super) native_addon_paths: &'a BTreeMap<PathBuf, String>,
    pub(super) bunfs_root: Option<&'a Path>,
    pub(super) debug_symbols: bool,
    pub(super) cjs_demanded_exports: &'a BTreeMap<PathBuf, BTreeSet<String>>,
    /// R-CJS-FLAT: the program is CommonJS-closed (the first walk's bit).
    pub(super) cjs_wrap_closed: bool,
    pub(super) cjs_wrap_reloads: bool,
    /// Defines that decide which `require` branches are dead.
    pub(super) defines: BranchDefines<'a>,
}

impl<'a> PrepInputs<'a> {
    pub(super) fn of(config: &WalkConfig<'a>, target: Option<&'a str>) -> Self {
        Self {
            project_root: config.project_root,
            target,
            compile_packages: config.compile_packages,
            package_wildcard: config.package_wildcard,
            watcher_original: config.npm_package_answers("@parcel/watcher"),
            native_addon_paths: config.native_addon_paths,
            bunfs_root: config.bunfs_root,
            debug_symbols: config.debug_symbols || config.strict_eval || config.checks_stdlib_uses,
            cjs_demanded_exports: config.cjs_demanded_exports,
            cjs_wrap_closed: config.cjs_wrap_closed,
            cjs_wrap_reloads: config.cjs_wrap_reloads,
            defines: BranchDefines {
                expressions: Some(config.parsed_defines),
                literals: Some(config.define),
            },
        }
    }
}

/// Owned copy of [`PrepInputs`] for a walk that prepares modules ahead
/// (never with `--bunfs-root`), taken when the walk starts.
#[derive(PartialEq)]
struct PrepConfig {
    project_root: PathBuf,
    target: Option<String>,
    compile_packages: HashSet<String>,
    package_wildcard: Option<PackageWildcard>,
    watcher_original: bool,
    native_addon_paths: BTreeMap<PathBuf, String>,
    debug_symbols: bool,
    cjs_demanded_exports: BTreeMap<PathBuf, BTreeSet<String>>,
    cjs_wrap_closed: bool,
    cjs_wrap_reloads: bool,
    expression_defines: perry_parser::defines::Defines,
    literal_defines: HashMap<String, DefineValue>,
}

impl PrepConfig {
    fn of(ctx: &CompilationContext, target: Option<&str>) -> Option<Self> {
        if ctx.bunfs_root.is_some() {
            return None;
        }
        Some(Self {
            project_root: ctx.project_root.clone(),
            target: target.map(str::to_string),
            compile_packages: ctx.compile_packages.clone(),
            package_wildcard: ctx.package_wildcard.clone(),
            watcher_original: WalkConfig::of(ctx).npm_package_answers("@parcel/watcher"),
            native_addon_paths: ctx.native_addon_paths.clone(),
            debug_symbols: ctx.debug_symbols || ctx.strict_eval || ctx.checks_stdlib_uses(),
            cjs_demanded_exports: ctx.cjs_demanded_exports.clone(),
            cjs_wrap_closed: ctx.cjs_wrap_closed,
            cjs_wrap_reloads: ctx.cjs_wrap_reloads,
            expression_defines: ctx.parsed_defines.clone(),
            literal_defines: ctx.define.clone(),
        })
    }

    /// Same settings except, possibly, the demanded CommonJS exports, which
    /// change only the modules they name, and the closed-world and reload bits,
    /// which change only the CommonJS-wrapped modules.
    fn same_except_demand(&self, other: &Self) -> bool {
        self.project_root == other.project_root
            && self.target == other.target
            && self.compile_packages == other.compile_packages
            && self.package_wildcard == other.package_wildcard
            && self.watcher_original == other.watcher_original
            && self.native_addon_paths == other.native_addon_paths
            && self.debug_symbols == other.debug_symbols
            && self.expression_defines == other.expression_defines
            && self.literal_defines == other.literal_defines
    }

    fn inputs(&self) -> PrepInputs<'_> {
        PrepInputs {
            project_root: &self.project_root,
            target: self.target.as_deref(),
            compile_packages: &self.compile_packages,
            package_wildcard: self.package_wildcard.as_ref(),
            watcher_original: self.watcher_original,
            native_addon_paths: &self.native_addon_paths,
            bunfs_root: None,
            debug_symbols: self.debug_symbols,
            cjs_demanded_exports: &self.cjs_demanded_exports,
            cjs_wrap_closed: self.cjs_wrap_closed,
            cjs_wrap_reloads: self.cjs_wrap_reloads,
            defines: BranchDefines {
                expressions: Some(&self.expression_defines),
                literals: Some(&self.literal_defines),
            },
        }
    }
}

/// The part of a module's classification its prepared source depends on.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct PrepClass {
    /// CommonJS source is wrapped as ESM (`compilePackages` or user source).
    pub(super) wrap_eligible: bool,
    /// The file is synthesized into a module exporting its parsed JSON.
    pub(super) is_json: bool,
    /// The file is synthesized into a module exporting its text.
    pub(super) is_text: bool,
    /// The module is the compile-time entry (`require.main`).
    pub(super) is_entry: bool,
}

impl PrepClass {
    /// The file's own text is program code. A JSON or text module's text is
    /// data: `require('./x.node')` or `import.meta.require` in it names
    /// nothing to load, and it need not parse as a program.
    pub(super) fn is_code(&self) -> bool {
        !self.is_json && !self.is_text
    }
}

/// A module's source ready for parsing, with the context effects the walk
/// applies and the diagnostics it prints.
#[derive(Clone)]
pub(super) struct PreparedSource {
    pub(super) class_family_syntax: Option<perry_hir::ir::ClassFamilySyntax>,
    pub(super) source: String,
    pub(super) was_cjs_wrapped: bool,
    pub(super) cjs_worker_filenames: Vec<String>,
    /// Recoverable parse warnings from the CommonJS wrap, printed by the walk.
    pub(super) messages: Vec<String>,
    /// Computed-`require` warnings from the CommonJS wrap, printed by the
    /// walk after `messages` when `CompilationContext::cjs_require_diagnostics`
    /// is on (the second walk turns it off). Always collected, so the
    /// prepared source does not depend on that setting.
    pub(super) computed_require_warnings: Vec<String>,
    /// The wrapped source under `PERRY_DEBUG_CJS_WRAP`, printed by the walk
    /// last.
    pub(super) wrap_dump: Option<String>,
    /// Built-in modules named by literal `require()`, `createRequire()()` or
    /// `getBuiltinModule` sites that need the stdlib, in source order
    /// (`node:` stripped).
    pub(super) stdlib_modules: Vec<String>,
    /// The literals that can name a builtin to load: an argument of a
    /// `createRequire()` function, any builtin's name beside `getBuiltinModule`.
    pub(super) loader_call_specifiers: Vec<String>,
    /// Lines before the original body in the wrapped source, for debug
    /// locations (`--debug-symbols` on a wrapped module only).
    pub(super) debug_prefix_line_count: Option<u32>,
}

impl PreparedSource {
    fn bytes(&self) -> usize {
        self.source.len()
            + self
                .messages
                .iter()
                .chain(&self.computed_require_warnings)
                .chain(&self.cjs_worker_filenames)
                .chain(&self.wrap_dump)
                .map(String::len)
                .sum::<usize>()
    }
}

/// Prepare an already-read module source: JSON/text synthesis, CommonJS wrap,
/// static-require transform and the scans over the result.
pub(super) fn prepare_from_raw(
    raw_source: String,
    canonical: &Path,
    class: PrepClass,
    inputs: &PrepInputs,
) -> Result<Box<PreparedSource>> {
    // JSON module import: turn the data file into a native ESM module whose
    // default export is the parsed value.
    let raw_source = if class.is_json {
        synthesize_json_module(&raw_source, canonical)?
    } else if class.is_text {
        // #5223: text-asset import. The file's contents are exposed verbatim as
        // the module's default export (a JS string). We never TS-parse the raw
        // text — instead we synthesize `export default "<escaped-contents>";`.
        // `serde_json::to_string` of a string produces a valid double-quoted JS
        // string literal with all required escaping (newlines, quotes, control
        // chars, unicode), so the contents round-trip byte-for-byte.
        let literal = serde_json::to_string(&raw_source).map_err(|e| {
            anyhow!(
                "Failed to encode text asset {} as a string literal: {}",
                canonical.display(),
                e
            )
        })?;
        format!("export default {};\n", literal)
    } else if let Some(text) = raw_source.strip_prefix('\u{feff}') {
        // SWC counts its bytes from after the byte order mark; `toString` and
        // the diagnostics read this text at its spans.
        text.to_string()
    } else {
        raw_source
    };
    // Issue #348: when a `compilePackages` target ships CommonJS (e.g. React
    // 18's `module.exports = require('./cjs/react.production.min.js')`),
    // rewrite the source as ESM before SWC parses it. Fire for
    // `compilePackages` targets (the original #348 case) AND for any user file
    // outside node_modules (#668 / #800): a user `.js` or `.ts` written in
    // CommonJS — `require(...)` / `module.exports` with no top-level ESM — is
    // rewritten to ESM here so `require("literal")` lands as a static namespace
    // import and flows through the normal resolution + init-order + codegen
    // path. A file that already has top-level `import`/`export` is not
    // CommonJS (`is_commonjs_file` returns false) and is left untouched.
    // The explicit CommonJS entry format supplies its wrapper bindings even
    // when the body only reads them and has no heuristic CJS source tokens.
    let is_cjs_entry = class.is_entry
        && canonical
            .extension()
            .and_then(|extension| extension.to_str())
            == Some("cjs");
    // Before the wrap, whose own text uses `createRequire` and names every
    // builtin module.
    let mut loader_call_specifiers = extract_loader_call_specifiers(&raw_source);
    loader_call_specifiers.extend(extract_builtin_name_literals(&raw_source));
    let was_cjs_wrapped = !perry_hir::NATIVE_FRONTEND_HOST
        && class.wrap_eligible
        && (is_cjs_entry || is_commonjs_file(&raw_source, canonical));
    let cjs_worker_filenames = if was_cjs_wrapped {
        super::worker_url::cjs_filenames(&raw_source, canonical)
    } else {
        Vec::new()
    };
    let raw_source = if cfg!(windows) && was_cjs_wrapped {
        super::super::cjs_wrap::slash_relative_requires(raw_source)
    } else {
        raw_source
    };
    let class_family_syntax = Some(super::super::cjs_wrap::family_syntax::analyze_path(
        &raw_source,
        canonical,
    ));
    let mut messages = Vec::new();
    let mut computed_require_warnings = Vec::new();
    let mut wrap_dump = None;
    // #5247 / #7036: when source locations are requested, capture where the
    // original module body lands inside the wrapped output so debug frames and
    // opt reports can map a wrapped-coordinate byte offset back to an
    // original-source line. The default build does no extra work.
    let mut body_prefix_lines: Option<u32> = None;
    let source = if was_cjs_wrapped {
        let (wrapped, body_off) = wrap_commonjs_with_addon_paths(
            &raw_source,
            canonical,
            crate::commands::compile::cjs_wrap::WrapOptions {
                target: inputs.target,
                is_entry_module: class.is_entry,
                compile_packages: Some(RequirePackages {
                    listed: inputs.compile_packages,
                    wildcard: inputs.package_wildcard,
                    watcher_original: inputs.watcher_original,
                    project_root: Some(inputs.project_root),
                    bunfs_root: inputs.bunfs_root,
                }),
                native_addon_paths: Some(inputs.native_addon_paths),
                demanded_exports: inputs.cjs_demanded_exports.get(canonical),
                closed_program: inputs.cjs_wrap_closed,
                reloads: inputs.cjs_wrap_reloads,
                defines: inputs.defines,
            },
            &mut messages,
            Some(&mut computed_require_warnings),
        );
        if std::env::var("PERRY_DEBUG_CJS_WRAP").is_ok() {
            wrap_dump = Some(format!(
                "=== CJS WRAP for {} ===\n{}\n=== END ===",
                canonical.display(),
                wrapped
            ));
        }
        if capture_wrap_offsets(inputs.debug_symbols) {
            // Preserve original-source locations after injecting the wrapper.
            body_prefix_lines = body_off.map(|off| {
                wrapped.as_bytes()[..off]
                    .iter()
                    .filter(|&&b| b == b'\n')
                    .count() as u32
            });
        }
        wrapped
    } else {
        raw_source
    };
    // #5247: the static-require transform may prepend `import * as` lines,
    // shifting BOTH the prefix and the body down by the same number of lines.
    // Capture the wrapped line count, run the transform, then add the line
    // delta to the prefix so the wrapped-line → original-line subtraction is
    // computed against the FINAL parsed source.
    let lines_before_transform = source.bytes().filter(|&b| b == b'\n').count();
    let (source, required) = if perry_hir::NATIVE_FRONTEND_HOST {
        (source, HashSet::new())
    } else {
        transform_static_literal_requires_with_bunfs(
            &source,
            inputs.compile_packages,
            canonical.parent().unwrap_or_else(|| Path::new(".")),
            canonical,
            inputs.bunfs_root,
            !was_cjs_wrapped,
        )
    };
    let source = if was_cjs_wrapped || required.is_empty() {
        source
    } else {
        name_created_requires(source, canonical, inputs.bunfs_root, &required)
    };
    // #8547: a builtin reached through `require("http")` never appears in the
    // ESM import walk, so `needs_stdlib` stayed false, the link came out
    // runtime-only, `perry-stdlib`'s dispatch init never ran, and every
    // stdlib-backed export returned `undefined` (`http.createServer` was the
    // reported case; the bug is not http-specific). The lowered body cannot
    // answer this — the CJS shim resolves the name through a generated runtime
    // switch that contains EVERY builtin — so recover it from the literal call
    // sites, which is what `extract_require_specifiers` already finds for CJS
    // wrapping. Dynamic `require(someVar)` stays undetectable and unchanged.
    let mut stdlib_modules = Vec::new();
    for spec in extract_require_specifiers(&source)
        .into_iter()
        .chain(loader_call_specifiers.iter().cloned())
    {
        if perry_hir::requires_stdlib(&spec) {
            stdlib_modules.push(spec.strip_prefix("node:").unwrap_or(&spec).to_string());
        }
    }
    // #11616: the same for `process.getBuiltinModule(id)` — a module asked for
    // by name was never imported, so auto-optimize stripped it and its methods
    // returned `undefined`. The id is a runtime string; take every quoted
    // `node:` literal in a module that mentions `getBuiltinModule`. The names
    // without the prefix are in the list above.
    if source.contains("getBuiltinModule") {
        for spec in node_specifier_literals(&source) {
            if perry_hir::requires_stdlib(spec) {
                stdlib_modules.push(spec.strip_prefix("node:").unwrap_or(spec).to_string());
            }
        }
    }
    let debug_prefix_line_count = match body_prefix_lines {
        Some(prefix_lines) if was_cjs_wrapped && capture_wrap_offsets(inputs.debug_symbols) => {
            let lines_after_transform = source.bytes().filter(|&b| b == b'\n').count();
            let added_lines = lines_after_transform.saturating_sub(lines_before_transform) as u32;
            Some(prefix_lines + added_lines)
        }
        _ => None,
    };
    Ok(Box::new(PreparedSource {
        class_family_syntax,
        source,
        was_cjs_wrapped,
        cjs_worker_filenames,
        messages,
        computed_require_warnings,
        wrap_dump,
        stdlib_modules,
        loader_call_specifiers,
        debug_prefix_line_count,
    }))
}

/// Whether to keep where each CommonJS module body lands in its wrapped text:
/// for source locations (`--debug-symbols`, `perry.eval = "error"`), for the checks of what a
/// module calls, and with the facts dump on, so
/// the ledger maps its wrapped-coordinate sites back to the source
/// (`W` records of the dump; nothing is emitted without the dump).
fn capture_wrap_offsets(debug_symbols: bool) -> bool {
    debug_symbols
        || std::env::var_os("PERRY_FACTS_DUMP").is_some()
        || std::env::var("PERRY_FACTS_STOP_ON_TOP").is_ok_and(|v| v == "1")
        || std::env::var("PERRY_FACTS_STOP_ON_ANYKEY").is_ok_and(|v| v == "1")
}

/// A plain source file (not an addon, Wasm or file-loader asset) read and,
/// when nothing in it needs the walk, prepared.
pub(super) enum ReadSource {
    /// The source names both `import.meta` and `require`: the
    /// `import.meta.require` rewrite records addons in the context, so the
    /// walk prepares this module itself from the bytes read here.
    NeedsWalk(String),
    Prepared {
        /// `extract_require_specifiers` of the raw source, in order.
        require_specs: Vec<String>,
        /// The relative `require` targets with a `.node` extension, in order.
        node_targets: Vec<PathBuf>,
        prepared: Result<Box<PreparedSource>>,
    },
}

/// Read and prepare a plain source file. Only valid without `--bunfs-root`:
/// with it the walk registers literal asset paths from the raw source.
pub(super) fn prepare_plain(
    canonical: &Path,
    class: PrepClass,
    inputs: &PrepInputs,
) -> Result<ReadSource> {
    debug_assert!(inputs.bunfs_root.is_none());
    let raw_source = reads::read_to_string(canonical)
        .map_err(|e| anyhow!("Failed to read {}: {}", canonical.display(), e))?;
    if class.is_code() && import_meta_require_may_apply(&raw_source) {
        return Ok(ReadSource::NeedsWalk(raw_source));
    }
    // CJS wrapping consumes literal `require()` sites and replaces them with
    // generated loader calls. The walk queues native targets before that
    // rewrite so the graph still authenticates and packages the selected
    // `.node` binary.
    let require_specs = if class.is_code() {
        extract_require_specifiers(&raw_source)
    } else {
        Vec::new()
    };
    let node_targets = require_specs
        .iter()
        .filter_map(|specifier| {
            super::super::resolve::resolve_relative_import_path(specifier, canonical)
        })
        .filter(|target| {
            target.extension().and_then(|extension| extension.to_str()) == Some("node")
        })
        .collect();
    let prepared = prepare_from_raw(raw_source, canonical, class, inputs);
    Ok(ReadSource::Prepared {
        require_specs,
        node_targets,
        prepared,
    })
}

/// A worker's result for one module.
pub(super) struct Prefetched {
    /// The classification the source was prepared for.
    pub(super) class: PrepClass,
    pub(super) read: Result<ReadSource>,
    /// The file system questions `read` rests on.
    pub(super) evidence: Evidence,
}

impl Prefetched {
    fn bytes(&self) -> usize {
        match &self.read {
            Ok(ReadSource::NeedsWalk(raw)) => raw.len(),
            Ok(ReadSource::Prepared { prepared, .. }) => {
                prepared.as_ref().map_or(0, |prepared| prepared.bytes())
            }
            Err(_) => 0,
        }
    }
}

/// Unconsumed prepared bytes above which workers stop starting new modules.
const READY_BYTES_LIMIT: usize = 512 * 1024 * 1024;
const MAX_WORKERS: usize = 4;

/// Worker threads for a walk: `CompilationContext::source_prep_workers`, or
/// one less than the available parallelism (the walk thread is busy too),
/// capped at 4. 0 prepares every module on the walk thread. On Next.js four
/// workers already leave the walk no module to wait for, and more only
/// compete with the walk thread for cores.
pub(super) fn worker_count(ctx: &CompilationContext) -> usize {
    ctx.source_prep_workers.unwrap_or_else(|| {
        std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .saturating_sub(1)
            .min(MAX_WORKERS)
    })
}

/// Owned copy of the settings workers read, taken when a walk starts.
pub(super) struct PrepSettings {
    config: PrepConfig,
    entry_canonical: Option<PathBuf>,
    aot_discovered_modules: HashSet<PathBuf>,
    compile_package_dirs: BTreeSet<PathBuf>,
    /// The walk is recorded: a result carries what its preparation asked.
    recorded: bool,
    /// Modules an earlier walk prepared, which this walk takes from there.
    earlier: HashSet<PathBuf>,
    /// Modules the walk takes over from an earlier build unless their files
    /// changed, and then it submits them itself: no guess needs one prepared.
    entered_before: HashSet<PathBuf>,
}

impl PrepSettings {
    /// `None` when modules cannot be prepared ahead (`--bunfs-root`).
    pub(super) fn of(
        ctx: &CompilationContext,
        target: Option<&str>,
        sources: &WalkSources,
    ) -> Option<Self> {
        Some(Self {
            config: PrepConfig::of(ctx, target)?,
            entry_canonical: ctx.entry_canonical.clone(),
            aot_discovered_modules: ctx.aot_discovered_modules.clone(),
            compile_package_dirs: ctx.compile_package_dirs.clone(),
            recorded: ctx.walk_records.is_some(),
            earlier: match sources {
                WalkSources::Reuse(earlier) => earlier.modules.keys().cloned().collect(),
                WalkSources::Keep(_) => HashSet::new(),
            },
            entered_before: super::record::entered_before(ctx),
        })
    }

    /// Prepare `canonical` the way the walk would if it routes the module to
    /// a plain native read; `None` for modules the walk handles otherwise.
    fn prefetch(&self, canonical: &Path) -> Option<Prefetched> {
        if canonical.extension().and_then(|ext| ext.to_str()) == Some("node")
            || is_wasm_asset(canonical)
            || self.earlier.contains(canonical)
        {
            return None;
        }
        let route = route(
            canonical,
            &RouteInputs {
                bunfs_root: None,
                compile_packages: &self.config.compile_packages,
                is_aot_discovered: self.aot_discovered_modules.contains(canonical),
                is_in_compile_package_dir: is_in_compile_package_dir(
                    canonical,
                    &self.compile_package_dirs,
                ),
            },
        );
        if route.should_use_js_runtime {
            return None;
        }
        let class = PrepClass {
            wrap_eligible: route.is_in_compiled_pkg || !route.is_in_node_modules,
            is_json: canonical.extension().and_then(|e| e.to_str()) == Some("json"),
            is_text: is_recognized_text_asset(canonical),
            is_entry: self.entry_canonical.as_deref() == Some(canonical),
        };
        let (read, evidence) = Evidence::of(self.recorded, || {
            prepare_plain(canonical, class, &self.config.inputs())
        });
        Some(Prefetched {
            class,
            read,
            evidence,
        })
    }
}

/// A plain module's prepared source as a walk consumed it.
enum KeptSource {
    Prepared {
        class: PrepClass,
        read: KeptRead,
        prepared: Box<PreparedSource>,
        /// The file system questions the preparation asked.
        evidence: Evidence,
    },
    // The module's semantic syntax, before context-dependent re-lowering.
    // Its build-time effects have already happened in this compilation.
    Normalized {
        prepared_source: String,
        module: Arc<swc_ecma_ast::Module>,
    },
}

impl KeptSource {
    fn was_cjs_wrapped(&self) -> bool {
        matches!(self, KeptSource::Prepared { prepared, .. } if prepared.was_cjs_wrapped)
    }
}

enum KeptRead {
    /// Prepared straight from the file ([`prepare_plain`]).
    Plain {
        require_specs: Vec<String>,
        node_targets: Vec<PathBuf>,
    },
    /// Prepared by the walk from this source, the file after the
    /// `import.meta.require` rewrite. The rewrite records addons in the
    /// context, so every walk runs it; its output decides reuse.
    AfterRewrite { raw_source: String },
}

/// The plain module sources one walk prepared, keyed by canonical path, with
/// the settings they were prepared for. The compile's first walk returns
/// them and its second walk takes them as an input; nothing else holds them.
#[derive(Default)]
pub(crate) struct PreparedSources {
    config: Option<PrepConfig>,
    modules: HashMap<PathBuf, KeptSource>,
}

impl PreparedSources {
    /// Modules held.
    #[cfg(test)]
    pub(super) fn len(&self) -> usize {
        self.modules.len()
    }

    /// Record `read`, prepared for `class` with the settings the walk
    /// started with (see [`WalkSources::start`]).
    pub(super) fn keep(
        &mut self,
        canonical: &Path,
        class: PrepClass,
        read: &ReadSource,
        evidence: Evidence,
    ) {
        if self.config.is_none() {
            return;
        }
        if let ReadSource::Prepared {
            require_specs,
            node_targets,
            prepared: Ok(prepared),
        } = read
        {
            self.modules.insert(
                canonical.to_path_buf(),
                KeptSource::Prepared {
                    class,
                    read: KeptRead::Plain {
                        require_specs: require_specs.clone(),
                        node_targets: node_targets.clone(),
                    },
                    prepared: prepared.clone(),
                    evidence,
                },
            );
        }
    }

    /// Record `prepared`, prepared by the walk for `class` from `raw_source`
    /// (the file after the `import.meta.require` rewrite).
    pub(super) fn keep_after_rewrite(
        &mut self,
        canonical: &Path,
        class: PrepClass,
        raw_source: String,
        prepared: &PreparedSource,
        evidence: Evidence,
    ) {
        if self.config.is_none() {
            return;
        }
        self.modules.insert(
            canonical.to_path_buf(),
            KeptSource::Prepared {
                class,
                read: KeptRead::AfterRewrite { raw_source },
                prepared: Box::new(prepared.clone()),
                evidence,
            },
        );
    }

    /// Take the source prepared straight from the file for `canonical`, if
    /// it was prepared for `class` (the settings were checked when the walk
    /// started). A source prepared after the rewrite stays for
    /// [`Self::take_after_rewrite`].
    pub(super) fn take(
        &mut self,
        canonical: &Path,
        class: PrepClass,
    ) -> Option<(ReadSource, Evidence)> {
        if !matches!(
            self.modules.get(canonical)?,
            KeptSource::Prepared {
                read: KeptRead::Plain { .. },
                ..
            }
        ) {
            return None;
        }
        let KeptSource::Prepared {
            class: kept_class,
            read:
                KeptRead::Plain {
                    require_specs,
                    node_targets,
                },
            prepared,
            evidence,
        } = self.modules.remove(canonical)?
        else {
            unreachable!("checked above");
        };
        let read = ReadSource::Prepared {
            require_specs,
            node_targets,
            prepared: Ok(prepared),
        };
        (kept_class == class).then_some((read, evidence))
    }

    /// Take the source the earlier walk prepared for `canonical` after the
    /// `import.meta.require` rewrite, if it was prepared for `class` from
    /// exactly `raw_source`, this walk's rewrite output.
    pub(super) fn take_after_rewrite(
        &mut self,
        canonical: &Path,
        class: PrepClass,
        raw_source: &str,
    ) -> Option<(Box<PreparedSource>, Evidence)> {
        if matches!(self.modules.get(canonical)?, KeptSource::Normalized { .. }) {
            return None;
        }
        match self.modules.remove(canonical)? {
            KeptSource::Prepared {
                class: kept_class,
                read:
                    KeptRead::AfterRewrite {
                        raw_source: kept_raw,
                    },
                prepared,
                evidence,
            } if kept_class == class && kept_raw == raw_source => Some((prepared, evidence)),
            _ => None,
        }
    }

    pub(super) fn keep_normalized(
        &mut self,
        canonical: &Path,
        source: &str,
        module: Arc<swc_ecma_ast::Module>,
    ) {
        self.modules.insert(
            canonical.to_path_buf(),
            KeptSource::Normalized {
                prepared_source: source.to_owned(),
                module,
            },
        );
    }

    pub(super) fn take_normalized(
        &mut self,
        canonical: &Path,
        source: &str,
    ) -> Result<Option<Arc<swc_ecma_ast::Module>>> {
        if !matches!(
            self.modules.get(canonical),
            Some(KeptSource::Normalized { .. })
        ) {
            return Ok(None);
        }
        let Some(KeptSource::Normalized {
            prepared_source,
            module,
        }) = self.modules.remove(canonical)
        else {
            unreachable!("checked above")
        };
        if prepared_source != source {
            return Err(anyhow!(
                "prepared source of {} changed after macro expansion; build-time effects cannot be repeated",
                canonical.display()
            ));
        }
        Ok(Some(module))
    }
}

/// What a walk does with prepared module sources besides using them.
pub(crate) enum WalkSources<'a> {
    /// Keep every plain module source this walk prepares, for a later walk.
    Keep(&'a mut PreparedSources),
    /// Use the sources an earlier walk prepared, where they were prepared for
    /// this walk's settings and classification.
    Reuse(&'a mut PreparedSources),
}

impl WalkSources<'_> {
    /// Called when a walk starts, before anything is prepared. Sources are
    /// kept for one set of settings and reused only under the same settings;
    /// the walk-thread path reads the same settings from the context, and
    /// nothing changes them while a walk runs.
    pub(super) fn start(&mut self, ctx: &CompilationContext, target: Option<&str>) {
        match self {
            WalkSources::Keep(sources) => {
                let config = PrepConfig::of(ctx, target);
                if sources.config != config {
                    sources
                        .modules
                        .retain(|_, phase| matches!(phase, KeptSource::Normalized { .. }));
                    sources.config = config;
                }
            }
            WalkSources::Reuse(sources) => {
                let config = PrepConfig::of(ctx, target);
                match (&config, &sources.config) {
                    (Some(new), Some(old)) if new.same_except_demand(old) => {
                        // Re-prepare only the modules whose demanded exports
                        // changed, and every CommonJS-wrapped one when the
                        // closed-world or reload bit changed; every other kept source
                        // still applies.
                        let bit_changed = new.cjs_wrap_closed != old.cjs_wrap_closed
                            || new.cjs_wrap_reloads != old.cjs_wrap_reloads;
                        sources.modules.retain(|path, phase| {
                            matches!(phase, KeptSource::Normalized { .. })
                                || (new.cjs_demanded_exports.get(path)
                                    == old.cjs_demanded_exports.get(path)
                                    && !(bit_changed && phase.was_cjs_wrapped()))
                        });
                    }
                    _ => sources
                        .modules
                        .retain(|_, phase| matches!(phase, KeptSource::Normalized { .. })),
                }
                sources.config = config;
            }
        }
    }
}

enum Slot {
    InFlight {
        released: bool,
    },
    /// A worker's result (`None`: not preparable ahead, or the worker
    /// panicked) and its byte count.
    Ready(Option<Box<Prefetched>>, usize),
    /// The walk claimed or released the module.
    Taken,
}

/// Who asked for a path to be prepared.
#[derive(Clone, Copy, PartialEq, Eq)]
enum AskedBy {
    Walk,
    Guess,
}

#[derive(Default)]
struct State {
    /// Paths the walk pushed; the last pushed is the walk's next pop.
    walk_queue: Vec<PathBuf>,
    /// Paths guessed from prepared sources; taken only when `walk_queue` is
    /// empty, newest first.
    guess_queue: Vec<PathBuf>,
    /// By canonical path.
    slots: HashMap<PathBuf, Slot>,
    ready_bytes: usize,
    finished: bool,
}

impl State {
    fn next(&mut self) -> Option<(PathBuf, AskedBy)> {
        let walk = self.walk_queue.pop().map(|path| (path, AskedBy::Walk));
        walk.or_else(|| Some((self.guess_queue.pop()?, AskedBy::Guess)))
    }
}

/// Modules prepared ahead of one walk. Lives for that walk only.
#[derive(Default)]
pub(super) struct SourcePrefetch {
    state: Mutex<State>,
    changed: Condvar,
}

impl SourcePrefetch {
    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poison| poison.into_inner())
    }

    /// Queue paths the walk just pushed, given in the walk's push order (the
    /// last one is popped first).
    pub(super) fn submit<'p>(&self, pushed: impl IntoIterator<Item = &'p PathBuf>) {
        let mut state = self.lock();
        let before = state.walk_queue.len();
        state.walk_queue.extend(pushed.into_iter().cloned());
        if state.walk_queue.len() != before {
            self.changed.notify_all();
        }
    }

    /// The walk is collecting `canonical`: its prepared value if a worker
    /// prepared it (waiting for one in flight), else `None` and the walk
    /// prepares it inline.
    pub(super) fn claim(&self, canonical: &Path) -> Option<Prefetched> {
        let mut state = self.lock();
        loop {
            match state.slots.get(canonical) {
                Some(Slot::InFlight { .. }) => {
                    state = self
                        .changed
                        .wait(state)
                        .unwrap_or_else(|poison| poison.into_inner());
                }
                Some(Slot::Ready(..)) => {
                    let Some(Slot::Ready(value, bytes)) =
                        state.slots.insert(canonical.to_path_buf(), Slot::Taken)
                    else {
                        unreachable!("slot checked above");
                    };
                    state.ready_bytes -= bytes;
                    self.changed.notify_all();
                    return value.map(|value| *value);
                }
                Some(Slot::Taken) => return None,
                None => {
                    state.slots.insert(canonical.to_path_buf(), Slot::Taken);
                    return None;
                }
            }
        }
    }

    /// The walk is done with `canonical` (collected it, or will never need a
    /// prepared value for it): drop anything prepared for it.
    pub(super) fn release(&self, canonical: &Path) {
        let mut state = self.lock();
        match state.slots.get_mut(canonical) {
            Some(Slot::InFlight { released }) => *released = true,
            Some(Slot::Ready(_, bytes)) => {
                let bytes = *bytes;
                state.ready_bytes -= bytes;
                state.slots.insert(canonical.to_path_buf(), Slot::Taken);
                self.changed.notify_all();
            }
            Some(Slot::Taken) => {}
            None => {
                state.slots.insert(canonical.to_path_buf(), Slot::Taken);
            }
        }
    }

    /// Stop the workers once their current module is done.
    pub(super) fn finish(&self) {
        self.lock().finished = true;
        self.changed.notify_all();
    }

    pub(super) fn work(&self, settings: &PrepSettings) {
        loop {
            let (path, asked_by) = {
                let mut state = self.lock();
                loop {
                    if state.finished {
                        return;
                    }
                    if state.ready_bytes <= READY_BYTES_LIMIT
                        && let Some(next) = state.next()
                    {
                        break next;
                    }
                    state = self
                        .changed
                        .wait(state)
                        .unwrap_or_else(|poison| poison.into_inner());
                }
            };
            self.prepare(settings, &path, asked_by);
        }
    }

    fn prepare(&self, settings: &PrepSettings, path: &Path, asked_by: AskedBy) {
        let Ok(canonical) = path.ask_canonicalize() else {
            return;
        };
        if asked_by == AskedBy::Guess && settings.entered_before.contains(&canonical) {
            return;
        }
        {
            let mut state = self.lock();
            if state.slots.contains_key(&canonical) {
                return;
            }
            state
                .slots
                .insert(canonical.clone(), Slot::InFlight { released: false });
        }
        // A panic here is the walk's to report: it prepares the module
        // inline, the same function on the same input.
        let value = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            settings.prefetch(&canonical)
        }))
        .ok()
        .flatten();
        // The module's own relative imports are likely the walk's next
        // modules. A wrong guess costs only work: results are keyed by
        // canonical path and are pure functions of it.
        let guesses = match &value {
            Some(Prefetched {
                read:
                    Ok(ReadSource::Prepared {
                        prepared: Ok(prepared),
                        ..
                    }),
                ..
            }) => collect_js_module_imports(&canonical, &prepared.source),
            _ => Vec::new(),
        };
        let mut state = self.lock();
        if let Some(slot) = state.slots.get_mut(&canonical) {
            if matches!(slot, Slot::InFlight { released: true }) {
                *slot = Slot::Taken;
            } else {
                let bytes = value.as_ref().map_or(0, Prefetched::bytes);
                *slot = Slot::Ready(value.map(Box::new), bytes);
                state.ready_bytes += bytes;
            }
        }
        state.guess_queue.extend(guesses.into_iter().rev());
        self.changed.notify_all();
    }
}

/// The files prepared for a walk that submits `submitted` and claims none.
#[cfg(test)]
pub(super) fn prepared_from(settings: &PrepSettings, submitted: &[PathBuf]) -> Vec<PathBuf> {
    let prefetch = SourcePrefetch::default();
    prefetch.submit(submitted);
    loop {
        let next = prefetch.lock().next();
        let Some((path, asked_by)) = next else {
            break;
        };
        prefetch.prepare(settings, &path, asked_by);
    }
    let state = prefetch.lock();
    state.slots.keys().cloned().collect()
}
