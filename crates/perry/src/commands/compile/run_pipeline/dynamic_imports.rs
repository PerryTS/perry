//! Dynamic-import plumbing: namespace targets and entries, per-module
//! `import()` targets, and the program's worker entries.

use super::*;

/// The per-module tables the parallel codegen workers read.
pub(super) struct DynamicImportTables {
    pub(super) dyn_target_paths: HashSet<PathBuf>,
    pub(super) namespace_reexport_targets: HashMap<String, BTreeMap<String, PathBuf>>,
    pub(super) deferred_namespace_export_targets: HashMap<(String, String), PathBuf>,
    pub(super) per_module_namespace_entries: HashMap<PathBuf, Vec<perry_codegen::NamespaceEntry>>,
    pub(super) cjs_namespace_paths: HashSet<PathBuf>,
    pub(super) per_module_dyn_import_targets: HashMap<PathBuf, HashMap<String, String>>,
    /// See [`may_register_loader_hooks`].
    pub(super) program_may_register_loader_hooks: bool,
}

/// Whether the program may register module loader hooks
/// (`module.register` / `module.registerHooks`), i.e. whether it can reach
/// `node:module`: it imports or requires it by name; it names a builtin by a
/// run-time string (`getBuiltinModule`, interpreted code); it reaches the
/// module by value (`ReachesNodeModuleByValue`: the global object or
/// `process` under a run-time key, the loader as a value); an open native
/// addon; or a dynamic `import()`/`require()` site keeps its run-time
/// fallback, which resolves any builtin by value. A site is closed when its
/// specifier is a string literal, with no import attributes, that resolved
/// to a compiled module or to a builtin other than `module`; without a hook
/// its value always names that target. When this is false the no-match arm
/// of a literal `import()` of a compiled module names no builtin (R3).
fn may_register_loader_hooks(
    ctx: &CompilationContext,
    per_module_dyn_import_targets: &HashMap<PathBuf, HashMap<String, String>>,
) -> bool {
    if ctx.native_module_imports.contains("module")
        || crate::commands::compile::optimized_libs::resolves_builtins_at_run_time(ctx)
        || ctx.reaches_node_module_by_value
        || ctx.native_addons_reach(perry_runtime_manifest::NodeApiReach::World)
    {
        return true;
    }
    ctx.native_modules.iter().any(|(path, hir_module)| {
        let targets = per_module_dyn_import_targets.get(path);
        let mut open = false;
        perry_hir::for_each_dynamic_import(hir_module, &mut |expr| {
            if let perry_hir::Expr::DynamicImport {
                arg,
                options,
                deferred_error,
                paths,
                ..
            } = expr
            {
                let closed = deferred_error.is_none()
                    && matches!(options.as_deref(), None | Some(perry_hir::Expr::Undefined))
                    && matches!(arg.as_ref(), perry_hir::Expr::String(spec)
                        if matches!(paths.as_slice(), [only] if only == spec)
                            && targets
                                .and_then(|targets| targets.get(spec))
                                .is_some_and(|prefix| prefix != "__native_mod__module"));
                open |= !closed;
            }
        });
        open
    })
}

pub(super) fn build(
    ctx: &CompilationContext,
    args: &CompileArgs,
    entry_path: &PathBuf,
    all_module_exports: &BTreeMap<String, BTreeMap<String, String>>,
    program_has_worker: bool,
) -> DynamicImportTables {
    // Issue #100: precompute the dynamic-import plumbing so the rayon
    // per-module compile worker has everything it needs.
    //
    //  1. `dyn_target_paths`: every native-module path that is the
    //     target of at least one `await import("...")` site anywhere
    //     in the program. Those modules need a `__perry_ns_<prefix>`
    //     global emitted + populated at the end of their `__init`.
    //  2. `path_to_module_name`: lookup from resolved path back to the
    //     `Module::name` string used for flatten_exports / Export
    //     source-key resolution.
    //  3. `per_module_namespace_entries`: for each dynamic-import
    //     target, the resolved `NamespaceEntry` list — driven by
    //     `flatten_exports` then enriched with kind info (Var /
    //     Function / Class / NestedNamespace) by walking the source
    //     module's HIR. Computed once here so the parallel codegen
    //     workers don't need cross-module HIR access.
    //  4. `per_module_dyn_import_targets`: for each module's own
    //     `Expr::DynamicImport` sites, the map from path-arg string
    //     to target sanitized prefix. Codegen at the dispatch site
    //     reads `@__perry_ns_<target_prefix>`.
    let sanitize_module_name = perry_codegen::symbol_names::module_prefix;
    let mut path_to_module_name: HashMap<PathBuf, String> = HashMap::new();
    let mut module_name_to_path: HashMap<String, PathBuf> = HashMap::new();
    for (path, hir_module) in &ctx.native_modules {
        path_to_module_name.insert(path.clone(), hir_module.name.clone());
        module_name_to_path.insert(hir_module.name.clone(), path.clone());
    }
    // Build normalized export views for `flatten_exports`. Each
    // module's `Export::ReExport::source`, `Export::ExportAll::source`,
    // and `Export::NamespaceReExport::source` strings hold the raw
    // specifier as written in source (`"./inner.ts"`); flatten_exports
    // keys its lookup on `Module::name`. Rewrite the source field of
    // every export to the target module's `Module::name` (via
    // `resolve_import` → `path_to_module_name`) so the cross-module
    // lookup resolves the right HIR. Borrow declarations instead of cloning
    // every module's function bodies and retained source text.
    let mut module_name_to_module: HashMap<
        String,
        super::super::export_analysis::ExportAnalysis<'_>,
    > = HashMap::new();
    for (path, hir_module) in &ctx.native_modules {
        let mut rewritten = super::super::export_analysis::ExportAnalysis::new(hir_module);
        for export in rewritten.exports.iter_mut() {
            match export {
                perry_hir::Export::ReExport { source, .. }
                | perry_hir::Export::ExportAll { source }
                | perry_hir::Export::NamespaceReExport { source, .. } => {
                    if let Some((resolved_path, _)) =
                        resolve_import_with_context(source, path, &ctx)
                    {
                        if let Some(name) = path_to_module_name.get(&resolved_path) {
                            *source = name.clone();
                        }
                    }
                }
                perry_hir::Export::Named { .. } => {}
            }
        }
        // #6304: `flatten_exports` also has to resolve `export { run }` where
        // `run` is an IMPORT binding (`import { run } from "./chunk.js"` — the
        // shape esbuild/bun emit for a shared chunk under `--splitting`). That
        // walk reads `Import::source`, which likewise holds the raw specifier,
        // so normalize it to `Module::name` on the same terms as the export
        // sources above. Unresolvable / native sources are left verbatim; the
        // resolver's `lookup` then misses and it falls back to the local
        // behaviour instead of naming a module that has no HIR.
        for import in rewritten.imports.iter_mut() {
            if import.is_native {
                continue;
            }
            if let Some((resolved_path, _)) =
                resolve_import_with_context(&import.source, path, &ctx)
            {
                if let Some(name) = path_to_module_name.get(&resolved_path) {
                    import.source = name.clone();
                }
            }
        }
        module_name_to_module.insert(hir_module.name.clone(), rewritten);
    }
    // Set of native-module paths that are dynamic-import targets. We
    // also build a parallel set keyed by Module::name for flatten_exports.
    let mut dyn_target_paths: std::collections::HashSet<PathBuf> = std::collections::HashSet::new();
    for hir_module in ctx.native_modules.values() {
        for import in &hir_module.imports {
            // `is_dynamic` covers dynamic-only synthetic edges;
            // `is_dynamic_target` (#1672) covers a static edge that is
            // ALSO the target of a dynamic `import()` in the same module.
            // Both need the target to emit `@__perry_ns_<prefix>`.
            if import.type_only || import.runtime_erased {
                continue;
            }
            if let Some(rp) = &import.resolved_path {
                // A static namespace value uses the same module-owned object
                // even when no dynamic import happens to request it too.
                let static_namespace = import.specifiers.iter().any(|specifier| match specifier {
                    perry_hir::ImportSpecifier::Namespace { .. } => true,
                    perry_hir::ImportSpecifier::Default { .. } => {
                        super::export_tables::default_import_binds_namespace(
                            ctx,
                            rp,
                            all_module_exports,
                        )
                    }
                    _ => false,
                });
                if import.is_dynamic || import.is_dynamic_target || static_namespace {
                    dyn_target_paths.insert(PathBuf::from(rp));
                }
            }
        }
    }

    // A module that namespace-imports ITSELF (`import * as Self from
    // "./this-module.ts"`) is its own namespace consumer: it needs its own
    // `@__perry_ns_<prefix>` global emitted and populated, which is what
    // membership in this set means. The populator runs before the module's
    // top-level body (see `CompileOptions::namespace_self_import`), because
    // that body may hand the whole namespace to a function that enumerates it
    // — trails' activesupport does exactly that through `include()`.
    for (path, hir_module) in &ctx.native_modules {
        let self_namespace_import = hir_module.imports.iter().any(|import| {
            !import.type_only
                && !import.runtime_erased
                && import
                    .specifiers
                    .iter()
                    .any(|spec| matches!(spec, perry_hir::ImportSpecifier::Namespace { .. }))
                && import
                    .resolved_path
                    .as_deref()
                    .is_some_and(|resolved| Path::new(resolved) == path.as_path())
        });
        if self_namespace_import {
            dyn_target_paths.insert(path.clone());
        }
    }
    // #7189: `export * as ns from "./m.ts"` names a member whose VALUE is
    // another module's namespace object. That object is exactly what
    // `@__perry_ns_<prefix>` already holds for dynamic-import targets, and
    // `emit_namespace_populator` already builds it correctly — including nested
    // namespaces of its own, recursively. So rather than invent a second way to
    // materialize one, mark every namespace-re-export TARGET as needing that
    // global, and point the member at it.
    //
    // Keyed by re-exporting module path → exported alias → target module path.
    let mut namespace_reexport_targets: HashMap<String, BTreeMap<String, PathBuf>> = HashMap::new();
    let lookup = |name: &str| module_name_to_module.get(name);
    let mut deferred_namespace_export_targets = std::collections::HashMap::new();
    for (path, hir_module) in &ctx.native_modules {
        // Do not stop at declarations written directly in this module. A
        // namespace value retains its identity through ordinary named and
        // export-all barrels too:
        //
        //   export * as util from "./util.js";  // core/index
        //   export { util } from "./core/index.js"; // external
        //   export * from "./external.js";      // public entry
        //
        // `flatten_exports` already follows those chains (and imported local
        // aliases) cycle-safely. Reusing its `nested_namespace_of` provenance
        // keeps the member pointed at the defining module's namespace instead
        // of inventing a callable/getter symbol in whichever barrel happened
        // to expose it last.
        for flat in perry_hir::flatten_exports(&hir_module.name, &lookup) {
            let Some(nested_name) = flat.nested_namespace_of else {
                continue;
            };
            let Some(target_path) = module_name_to_path.get(&nested_name).cloned() else {
                // Native namespaces (`node:path`, etc.) are classified by the
                // namespace-populator path and do not have a native-module
                // object/global to register here.
                continue;
            };
            if flat.nested_namespace_deferred {
                deferred_namespace_export_targets.insert(
                    (path.to_string_lossy().to_string(), flat.name.clone()),
                    target_path.clone(),
                );
            }
            namespace_reexport_targets
                .entry(path.to_string_lossy().to_string())
                .or_default()
                .insert(flat.name, target_path.clone());
            // The target needs its own `@__perry_ns_` global emitted and
            // populated, which is what being in this set means.
            dyn_target_paths.insert(target_path);
        }
    }

    // Per-module precomputed namespace_entries (keyed by path).
    let mut per_module_namespace_entries: HashMap<PathBuf, Vec<perry_codegen::NamespaceEntry>> =
        HashMap::new();
    // CommonJS (and JSON) namespaces that also take the evaluated
    // `module.exports` keys at run time: Bun's interop exposes them all, and
    // the static lexer only sees the literal shapes.
    let mut cjs_namespace_paths: HashSet<PathBuf> = HashSet::new();
    for target_path in &dyn_target_paths {
        let target_hir = match ctx.native_modules.get(target_path) {
            Some(m) => m,
            None => continue, // native/JS module — handled elsewhere
        };
        let target_name = target_hir.name.clone();
        let lookup = |s: &str| module_name_to_module.get(s);
        let flat = perry_hir::flatten_exports(&target_name, &lookup);
        let mut entries: Vec<perry_codegen::NamespaceEntry> = Vec::new();
        for fe in flat {
            // A class dead-zone marker is exported only for importers in the
            // class's import cycle to read; it is no namespace member (#15750).
            if fe
                .name
                .starts_with(perry_hir::lower::class_tdz::CLASS_BINDING_PREFIX)
            {
                continue;
            }
            // Locate source module's HIR (where the binding lives).
            let source_mod = module_name_to_module
                .get(&fe.source_module)
                .map(|view| view.module);
            // `flatten_exports` intentionally retains interfaces and aliases
            // so the type resolver can follow their barrel chains. A dynamic
            // import or nested namespace re-export is a JavaScript object,
            // though, and must not expose those erased declarations as own
            // enumerable properties with `undefined` values (#8904).
            if fe.nested_namespace_of.is_none()
                && source_mod
                    .map(|module| module.is_type_only_export_binding(&fe.source_local))
                    .unwrap_or(false)
            {
                continue;
            }
            let source_prefix = source_mod
                .map(|m| sanitize_module_name(&m.name))
                .unwrap_or_else(|| sanitize_module_name(&fe.source_module));
            let kind = if let Some(nested) = &fe.nested_namespace_of {
                if !module_name_to_module.contains_key(nested)
                    && perry_hir::is_native_module_specifier(nested)
                {
                    perry_codegen::NamespaceEntryKind::NativeNamespace {
                        specifier: nested.clone(),
                    }
                } else {
                    let nested_prefix = module_name_to_module
                        .get(nested)
                        .map(|view| sanitize_module_name(&view.module.name))
                        .unwrap_or_else(|| sanitize_module_name(nested));
                    if fe.nested_namespace_deferred {
                        perry_codegen::NamespaceEntryKind::DeferredNamespace {
                            source_prefix: nested_prefix,
                        }
                    } else {
                        perry_codegen::NamespaceEntryKind::NestedNamespace {
                            source_prefix: nested_prefix,
                        }
                    }
                }
            } else if fe.source_module == target_name {
                // Local binding — find what kind it is in target_hir. A
                // declaration is the export only while it `is_exported`: a
                // written one is exported as its mutable local (a getter).
                if let Some(func) = target_hir
                    .functions
                    .iter()
                    .find(|f| f.name == fe.source_local && f.is_exported)
                {
                    perry_codegen::NamespaceEntryKind::LocalFunction {
                        wrap_symbol: namespace_local_function_wrapper_symbol(
                            &target_hir.name,
                            &func.name,
                        ),
                    }
                } else if let Some(class) = target_hir
                    .classes
                    .iter()
                    .find(|c| c.name == fe.source_local && c.is_exported)
                {
                    perry_codegen::NamespaceEntryKind::LocalClass { class_id: class.id }
                } else if let Some(global) = target_hir
                    .globals
                    .iter()
                    .find(|g| g.name == fe.source_local)
                {
                    let gname = format!(
                        "perry_global_{}__{}",
                        sanitize_module_name(&target_hir.name),
                        global.id
                    );
                    perry_codegen::NamespaceEntryKind::LocalVar { global_name: gname }
                } else if let Some(func) = target_hir
                    .exported_functions
                    .iter()
                    .find(|(n, _)| n == &fe.source_local || n == &fe.name)
                    .and_then(|(_, fid)| target_hir.functions.iter().find(|f| f.id == *fid))
                {
                    // Alias export bound to a declared function
                    // (`export const decodeEffect = decodeUnknownEffect`).
                    // The ForeignVar fallback below getter-CALLS
                    // `perry_fn_<mod>__<alias>` — but for aliases that symbol
                    // is the #460 forwarding wrapper (the function body), so
                    // the populator EXECUTED the function with zeroed args at
                    // module init (Effect SchemaParser: decodeUnknownEffect
                    // ran during init → "Cannot read properties of undefined
                    // (reading 'checks')"). Resolve to the ORIGIN function's
                    // closure singleton instead, matching plain declarations.
                    perry_codegen::NamespaceEntryKind::LocalFunction {
                        wrap_symbol: namespace_local_function_wrapper_symbol(
                            &target_hir.name,
                            &func.name,
                        ),
                    }
                } else {
                    // Best-effort: treat unknown locals as Var sourced
                    // by getter. This covers re-export shapes that the
                    // local-detection misses; the cross-module getter
                    // for the same module returns the value too.
                    perry_codegen::NamespaceEntryKind::ForeignVar {
                        source_prefix: sanitize_module_name(&target_hir.name),
                        source_local: fe.source_local.clone(),
                    }
                }
            } else {
                // Cross-module binding. Determine if it's a function in
                // the source module so codegen can emit the closure
                // singleton path; otherwise treat as a foreign var
                // (`perry_fn_<src>__<local>()` getter).
                if let Some(src) = source_mod {
                    if let Some(func) = src
                        .functions
                        .iter()
                        .find(|f| f.name == fe.source_local && f.is_exported)
                    {
                        perry_codegen::NamespaceEntryKind::ForeignFunction {
                            source_prefix: source_prefix.clone(),
                            source_local: fe.source_local.clone(),
                            param_count: func.params.len(),
                        }
                    } else if let Some(class) = src
                        .classes
                        .iter()
                        .find(|c| c.name == fe.source_local && c.is_exported)
                    {
                        perry_codegen::NamespaceEntryKind::LocalClass { class_id: class.id }
                    } else if let Some(func) = src
                        .exported_functions
                        .iter()
                        .find(|(n, _)| n == &fe.source_local || n == &fe.name)
                        .and_then(|(_, fid)| src.functions.iter().find(|f| f.id == *fid))
                    {
                        // Cross-module alias of a declared function — same
                        // hazard as the local-binding arm above: the
                        // ForeignVar getter-call would EXECUTE the forwarding
                        // wrapper. Route to the origin function's closure
                        // singleton via ForeignFunction under its ORIGIN name.
                        perry_codegen::NamespaceEntryKind::ForeignFunction {
                            source_prefix: source_prefix.clone(),
                            source_local: func.name.clone(),
                            param_count: func.params.len(),
                        }
                    } else {
                        perry_codegen::NamespaceEntryKind::ForeignVar {
                            source_prefix: source_prefix.clone(),
                            source_local: fe.source_local.clone(),
                        }
                    }
                } else {
                    perry_codegen::NamespaceEntryKind::ForeignVar {
                        source_prefix: source_prefix.clone(),
                        source_local: fe.source_local.clone(),
                    }
                }
            };
            entries.push(perry_codegen::NamespaceEntry {
                name: fe.name,
                kind,
            });
        }
        // A JSON module is `module.exports` too: `require("./x.json")` is the
        // parsed value.
        if is_wrapped_cjs(target_hir) || target_path.extension().is_some_and(|ext| ext == "json") {
            if ctx.bun_platform {
                cjs_namespace_paths.insert(target_path.clone());
            }
            // Node's CJS namespace has two aliases for the exact evaluated
            // `module.exports` object. Do not clone/project it: identity with
            // require(), the default import, and shared nested values matters.
            let default_kind = entries
                .iter()
                .find(|entry| entry.name == "default")
                .map(|entry| entry.kind.clone())
                .unwrap_or_else(|| perry_codegen::NamespaceEntryKind::ForeignVar {
                    source_prefix: sanitize_module_name(&target_hir.name),
                    source_local: "default".to_string(),
                });
            if !entries.iter().any(|entry| entry.name == "default") {
                entries.push(perry_codegen::NamespaceEntry {
                    name: "default".to_string(),
                    kind: default_kind.clone(),
                });
            }
            if !entries.iter().any(|entry| entry.name == "module.exports") {
                entries.push(perry_codegen::NamespaceEntry {
                    name: "module.exports".to_string(),
                    kind: default_kind,
                });
            }
        }
        // A CommonJS module's record binding is plumbing, not a member.
        entries.retain(|entry| !perry_hir::is_cjs_record_export(&entry.name));
        // ECMA-262 10.4.6: a namespace's string keys are its export names
        // in code-unit order; the namespace layout is that sequence.
        entries.sort_by(|a, b| a.name.encode_utf16().cmp(b.name.encode_utf16()));
        per_module_namespace_entries.insert(target_path.clone(), entries);
    }
    // Namespace entries own their results; release the normalized edge views.
    drop(module_name_to_module);
    // For each consumer module, map every `Expr::DynamicImport` arg-path
    // string (as resolved in `collect_modules`) to the target's
    // sanitized prefix. Built by scanning the consumer's imports for
    // `is_dynamic == true` (dynamic-only edges) or `is_dynamic_target ==
    // true` (#1672: a static edge that is also a dynamic-import target)
    // and reading the `source` + `resolved_path`.
    let mut per_module_dyn_import_targets: HashMap<PathBuf, HashMap<String, String>> =
        HashMap::new();
    // Every compiled worker entry under its absolute paths (the spelling the
    // program used and the canonical one). The entry's `main` registers them
    // with the runtime worker entry table.
    let mut worker_entries: BTreeSet<(String, String)> = BTreeSet::new();
    for (path, hir_module) in &ctx.native_modules {
        let mut local_map: HashMap<String, String> = HashMap::new();
        let mut worker_paths = HashSet::new();
        perry_hir::for_each_worker_new(hir_module, &mut |expr| {
            if let perry_hir::Expr::WorkerNew { paths, .. } = expr {
                worker_paths.extend(paths.iter().cloned());
            }
        });
        for import in &hir_module.imports {
            if !(import.is_dynamic || import.is_dynamic_target) {
                continue;
            }
            let rp = match &import.resolved_path {
                Some(p) => PathBuf::from(p),
                None => {
                    // #1671: a dynamic `import('hono/jsx/server')` resolves to a
                    // known node-submodule with no compiled-source backing — the
                    // runtime ships its namespace. Record a sentinel prefix the
                    // dynamic-import codegen recognises and routes to
                    // `js_node_submodule_namespace` (instead of rejecting).
                    if let Some(key) =
                        self::collect_modules::known_node_submodule_key(&import.source)
                    {
                        local_map.insert(import.source.clone(), format!("__node_submod__{}", key));
                    } else if import.is_native {
                        // #1673: a dynamic `import('node:crypto')` /
                        // `import('node:util')` targets a general native builtin
                        // that is NOT in the node-submodule table and has no
                        // compiled-source backing. The runtime builds its
                        // namespace object via `js_create_native_module_namespace`
                        // (the same object `require('node:crypto')` and `import *
                        // as` produce). Record a `__native_mod__<name>` sentinel,
                        // keyed by the `node:`-stripped module name, that the
                        // dynamic-import codegen routes to that builder. An
                        // unsupported builtin never reaches here (`is_native` is
                        // false for it → no map entry → the dispatch rejects,
                        // matching Node's failure mode).
                        let native_name = import
                            .source
                            .strip_prefix("node:")
                            .unwrap_or(&import.source);
                        local_map.insert(
                            import.source.clone(),
                            format!("__native_mod__{}", native_name),
                        );
                    }
                    continue;
                }
            };
            let target_name = match path_to_module_name.get(&rp) {
                Some(n) => n.clone(),
                None => continue,
            };
            let target_prefix = sanitize_module_name(&target_name);
            if worker_paths.contains(&import.source) {
                // Preserve the lexical URL spelling, including .js -> .ts
                // resolution and Bun virtual roots. Canonicalizing here would
                // lose the href produced by new URL(path, import.meta.url).
                let file_url = if Path::new(&import.source).is_absolute() {
                    url::Url::from_file_path(&import.source).ok()
                } else {
                    url::Url::from_file_path(path)
                        .ok()
                        .and_then(|base| base.join(&import.source).ok())
                };
                if let Some(url) = file_url {
                    if let Ok(path) = url.to_file_path() {
                        let path = path.to_string_lossy().into_owned();
                        worker_entries.insert((path.clone(), target_prefix.clone()));
                        local_map.insert(path, target_prefix.clone());
                    }
                    local_map.insert(url.to_string(), target_prefix.clone());
                }
                worker_entries.insert((rp.to_string_lossy().into_owned(), target_prefix.clone()));
            }
            local_map.insert(import.source.clone(), target_prefix);
        }
        if !local_map.is_empty() {
            per_module_dyn_import_targets.insert(path.clone(), local_map);
        }
    }
    // Worker entries named only by `new URL("<literal>", import.meta.url)`.
    for (lexical, canonical) in &ctx.worker_url_entries {
        let Some(target_name) = path_to_module_name.get(canonical) else {
            continue;
        };
        let target_prefix = sanitize_module_name(target_name);
        for path in [lexical, canonical] {
            worker_entries.insert((path.to_string_lossy().into_owned(), target_prefix.clone()));
        }
    }
    // The program entry is already compiled. It is a valid worker entry even
    // when a filename expression (e.g. __filename or fileURLToPath) is opaque
    // to call-site discovery; register it through the existing entry table.
    // A native worker image is started by its host, never through Perry's
    // worker entry table.
    if program_has_worker && !args.native_worker_image {
        if let Some(module) = ctx.native_modules.get(entry_path) {
            let prefix = sanitize_module_name(&module.name);
            worker_entries.insert((entry_path.to_string_lossy().into_owned(), prefix.clone()));
            if let Ok(lexical) = std::path::absolute(&args.input) {
                worker_entries.insert((lexical.to_string_lossy().into_owned(), prefix));
            }
        }
    }
    perry_codegen::set_worker_entries(worker_entries.into_iter().collect());
    let program_may_register_loader_hooks =
        may_register_loader_hooks(ctx, &per_module_dyn_import_targets);
    DynamicImportTables {
        program_may_register_loader_hooks,
        dyn_target_paths,
        namespace_reexport_targets,
        deferred_namespace_export_targets,
        per_module_namespace_entries,
        cjs_namespace_paths,
        per_module_dyn_import_targets,
    }
}

#[cfg(test)]
mod loader_hook_fact_tests {
    use super::*;

    /// The fact for a one-module program `source` whose `import()` site has
    /// `paths` and dispatch map `targets`, after feature detection.
    fn fact(source: &str, paths: &[&str], targets: &[(&str, &str)]) -> bool {
        let path = PathBuf::from("/tmp/loader-hook-fact/main.ts");
        let ast = perry_parser::parse_typescript(source, "main.ts").expect("parses");
        let mut module =
            perry_hir::lower_module(&ast, "main", "/tmp/loader-hook-fact/main.ts").expect("lowers");
        perry_hir::for_each_dynamic_import_mut(&mut module, &mut |expr| {
            if let perry_hir::Expr::DynamicImport { paths: p, .. } = expr {
                *p = paths.iter().map(|s| s.to_string()).collect();
            }
        });
        let mut ctx = CompilationContext::new(PathBuf::from("/tmp"));
        ctx.native_modules.insert(path.clone(), module);
        crate::commands::compile::collect_modules::feature_detect::detect_program_optional_feature_usage(
            &mut ctx,
        )
        .unwrap();
        let mut per_module: HashMap<PathBuf, HashMap<String, String>> = HashMap::new();
        per_module.insert(
            path,
            targets
                .iter()
                .map(|(s, p)| (s.to_string(), p.to_string()))
                .collect(),
        );
        may_register_loader_hooks(&ctx, &per_module)
    }

    const UI: &[(&str, &str)] = &[("./ui.ts", "ui_ts")];

    #[test]
    fn literal_imports_of_compiled_modules_and_builtins_register_no_hooks() {
        let src =
            "async function f() { const m: any = await import(\"./ui.ts\"); return m.Ui; }\nf();\n";
        assert!(!fact(src, &["./ui.ts"], UI));
        let vm = "async function f() { const m: any = await import(\"node:vm\"); return m.Script; }\nf();\n";
        assert!(!fact(vm, &["node:vm"], &[("node:vm", "__native_mod__vm")]));
    }

    #[test]
    fn a_site_that_keeps_its_fallback_may_reach_node_module() {
        // A computed specifier resolves any builtin by value.
        let computed = "async function f(p: any) { const m: any = await import(p); return m.Ui; }\nf(process.argv[2]);\n";
        assert!(fact(computed, &[], &[]));
        // An unresolved package literal keeps the fallback too.
        let package = "async function f() { const m: any = await import(\"not-installed\"); return m.x; }\nf();\n";
        assert!(fact(package, &[], &[]));
        // A literal import of node:module itself.
        let module = "async function f() { const m: any = await import(\"node:module\"); return m.registerHooks; }\nf();\n";
        assert!(fact(
            module,
            &["node:module"],
            &[("node:module", "__native_mod__module")]
        ));
    }

    #[test]
    fn literal_process_members_do_not_reach_node_module() {
        let source = "process.stdout.write(\"x\"); const h: any = process.env.HOME; process.on(\"exit\", () => {});\nasync function f() { const m: any = await import(\"./ui.ts\"); return m.Ui; }\nf();\n";
        assert!(!fact(source, &["./ui.ts"], UI));
    }

    #[test]
    fn node_module_reached_by_name_or_value_registers_hooks() {
        let lit =
            "async function f() { const m: any = await import(\"./ui.ts\"); return m.Ui; }\nf();\n";
        for prefix in [
            // The global object under a run-time key.
            "const k: any = process.argv[2]; const g: any = (globalThis as any)[k];\n",
            // getBuiltinModule names a builtin by a run-time string.
            "const mod: any = process.getBuiltinModule(\"node:module\");\n",
            // process under a run-time key, and process as a value.
            "const k: any = process.argv[2]; const v: any = (process as any)[k];\n",
            "function keep(p: any) { return p; }\nconst p: any = keep(process);\n",
        ] {
            let source = format!("{prefix}{lit}");
            assert!(fact(&source, &["./ui.ts"], UI), "{source}");
        }
        let src =
            "async function f() { const m: any = await import(\"./ui.ts\"); return m.Ui; }\nf();\n";
        let path = PathBuf::from("/tmp/loader-hook-fact/main.ts");
        let ast = perry_parser::parse_typescript(src, "main.ts").expect("parses");
        let mut module =
            perry_hir::lower_module(&ast, "main", "/tmp/loader-hook-fact/main.ts").expect("lowers");
        perry_hir::for_each_dynamic_import_mut(&mut module, &mut |expr| {
            if let perry_hir::Expr::DynamicImport { paths, .. } = expr {
                *paths = vec!["./ui.ts".into()];
            }
        });
        let mut ctx = CompilationContext::new(PathBuf::from("/tmp"));
        ctx.native_modules.insert(path.clone(), module);
        // An import or require of `node:module` by name.
        ctx.native_module_imports.insert("module".into());
        let mut per_module = HashMap::new();
        per_module.insert(
            path,
            UI.iter()
                .map(|(s, p)| (s.to_string(), p.to_string()))
                .collect::<HashMap<_, _>>(),
        );
        assert!(may_register_loader_hooks(&ctx, &per_module));
    }
}
