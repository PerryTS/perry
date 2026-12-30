//! Dynamic-import plumbing: namespace targets and entries, per-module
//! `import()` targets, and the program's worker entries.

use std::sync::Arc;

use super::*;

use super::super::pass_results::FactsOf;
use namespaces::{ModuleView, Namespaces, Program, Shape};

mod namespaces;
#[cfg(test)]
mod namespaces_tests;

pub(crate) use namespaces::KeptNamespaces;

/// The tables the parallel codegen workers read.
pub(super) struct DynamicImportTables {
    pub(super) namespaces: Arc<Namespaces>,
    /// See [`import_call_paths`].
    pub(super) import_call_paths: HashSet<PathBuf>,
    pub(super) per_module_dyn_import_targets: HashMap<PathBuf, HashMap<String, String>>,
    /// See [`may_register_loader_hooks`].
    pub(super) program_may_register_loader_hooks: bool,
}

/// What a session keeps of the pass.
#[derive(Default)]
pub(crate) struct KeptDynamicImports {
    /// What the namespaces read of each module, and the `paths` of its
    /// `new Worker` sites.
    shapes: FactsOf<Arc<(Shape, BTreeSet<String>)>>,
    /// The `import()` sites of each module.
    sites: FactsOf<Arc<ImportSites>>,
    namespaces: KeptNamespaces,
}

/// An `import()` site: `Some(specifier)` where it names one module by a
/// string literal and has no attributes, `None` where it keeps its run-time
/// fallback whatever the program holds.
type ImportSite = Option<String>;

#[derive(Debug, Default, PartialEq)]
struct ImportSites {
    all: Vec<ImportSite>,
    /// The sources an `import()` names. A computed `require` is a site too,
    /// and reads no namespace of a module that still runs.
    called: BTreeSet<String>,
}

fn import_sites(module: &perry_hir::Module) -> ImportSites {
    let mut sites = ImportSites::default();
    perry_hir::for_each_dynamic_import(module, &mut |expr| {
        if let perry_hir::Expr::DynamicImport {
            arg,
            options,
            deferred_error,
            paths,
            synchronous,
            deferred,
            ..
        } = expr
        {
            if !synchronous && !deferred {
                sites.called.extend(paths.iter().cloned());
            }
            let literal = match arg.as_ref() {
                perry_hir::Expr::String(spec)
                    if deferred_error.is_none()
                        && matches!(
                            options.as_deref(),
                            None | Some(perry_hir::Expr::Undefined)
                        )
                        && matches!(paths.as_slice(), [only] if only == spec) =>
                {
                    Some(spec.clone())
                }
                _ => None,
            };
            sites.all.push(literal);
        }
    });
    sites
}

/// The sites of `module`: those of the build before while it reads the same.
fn sites_of(
    ctx: &CompilationContext,
    path: &Path,
    module: &perry_hir::Module,
) -> Result<Arc<ImportSites>> {
    let kept = ctx.pass_results.as_deref();
    let kept = kept.map(|kept| &kept.dynamic_imports.sites);
    FactsOf::of(kept, path, ctx.final_identities.get(path), || {
        Arc::new(import_sites(module))
    })
}

/// The ES modules an `import()` names. A CommonJS or JSON target fills its
/// namespace from the exports its body leaves.
///
/// The answer for a module rests on other modules, so it is not kept: every
/// build joins the sites, which are kept by module, with the edges and the
/// targets the program has now.
fn import_call_paths(ctx: &CompilationContext) -> Result<HashSet<PathBuf>> {
    let mut targets = HashSet::new();
    for (path, module) in &ctx.native_modules {
        let mut edges = module
            .imports
            .iter()
            .filter(|import| import.is_dynamic || import.is_dynamic_target)
            .filter_map(|import| Some((&import.source, import.resolved_path.as_ref()?)))
            .peekable();
        if edges.peek().is_none() {
            continue;
        }
        let sites = sites_of(ctx, path, module)?;
        targets.extend(
            edges
                .filter(|(source, _)| sites.called.contains(*source))
                .map(|(_, target)| PathBuf::from(target)),
        );
    }
    targets.retain(|path| {
        ctx.native_modules
            .get(path)
            .is_some_and(|module| !is_wrapped_cjs(module))
            && path.extension().is_none_or(|ext| ext != "json")
    });
    Ok(targets)
}

fn worker_paths(module: &perry_hir::Module) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    perry_hir::for_each_worker_new(module, &mut |expr| {
        if let perry_hir::Expr::WorkerNew { paths, .. } = expr {
            found.extend(paths.iter().cloned());
        }
    });
    found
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
) -> Result<bool> {
    if ctx.native_module_imports.contains("module")
        || crate::commands::compile::optimized_libs::resolves_builtins_at_run_time(ctx)
        || ctx.reaches_node_module_by_value
        || ctx.native_addons_reach(perry_runtime_manifest::NodeApiReach::World)
    {
        return Ok(true);
    }
    for (path, module) in &ctx.native_modules {
        let sites = sites_of(ctx, path, module)?;
        let targets = per_module_dyn_import_targets.get(path);
        let closed = |site: &ImportSite| {
            site.as_ref()
                .and_then(|spec| targets?.get(spec))
                .is_some_and(|prefix| prefix != "__native_mod__module")
        };
        if !sites.all.iter().all(closed) {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn build(
    ctx: &CompilationContext,
    args: &CompileArgs,
    entry_path: &Path,
    all_module_exports: &BTreeMap<String, BTreeMap<String, String>>,
    program_has_worker: bool,
) -> Result<DynamicImportTables> {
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
    for (path, hir_module) in &ctx.native_modules {
        path_to_module_name.insert(path.clone(), hir_module.name.clone());
    }
    let kept = ctx.pass_results.as_deref();
    let kept = kept.map(|kept| &kept.dynamic_imports);
    let mut found = Vec::with_capacity(ctx.native_modules.len());
    for (path, module) in &ctx.native_modules {
        let kept = kept.map(|kept| &kept.shapes);
        found.push(FactsOf::of(
            kept,
            path,
            ctx.final_identities.get(path),
            || Arc::new((Shape::of(module), worker_paths(module))),
        )?);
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
    let import_call_paths = import_call_paths(ctx)?;
    let name_of = |source: &str, path: &Path| {
        let (target, _) = resolve_import_with_context(source, path, ctx)?;
        path_to_module_name.get(&target).cloned()
    };
    let views = ctx.native_modules.iter().zip(&found);
    let program = Program {
        modules: views
            .map(|((path, module), found)| {
                ModuleView::of(path, module, found.clone(), |source| name_of(source, path))
            })
            .collect(),
        requested: dyn_target_paths,
        bun_platform: ctx.bun_platform,
    };
    let namespaces = program.namespaces(kept.map(|kept| &kept.namespaces))?;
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
    for ((path, hir_module), found) in ctx.native_modules.iter().zip(&found) {
        let worker_paths = &found.1;
        let mut local_map: HashMap<String, String> = HashMap::new();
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
                if import.source.starts_with("/$bunfs/") {
                    // Has no drive, so on Windows it is no file URL below.
                    worker_entries.insert((import.source.clone(), target_prefix.clone()));
                    let url = format!("file://{}", import.source);
                    local_map.insert(url, target_prefix.clone());
                }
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
    if program_has_worker
        && !args.native_host.native_worker_image
        && let Some(module) = ctx.native_modules.get(entry_path)
    {
        let prefix = sanitize_module_name(&module.name);
        worker_entries.insert((entry_path.to_string_lossy().into_owned(), prefix.clone()));
        if let Ok(lexical) = std::path::absolute(&args.input) {
            worker_entries.insert((lexical.to_string_lossy().into_owned(), prefix));
        }
    }
    perry_codegen::set_worker_entries(worker_entries.into_iter().collect());
    let program_may_register_loader_hooks =
        may_register_loader_hooks(ctx, &per_module_dyn_import_targets)?;
    if let Some(kept) = kept {
        let in_program = |path: &Path| ctx.native_modules.contains_key(path);
        kept.shapes.finish("namespace shapes", in_program);
        kept.sites.finish("import() sites", in_program);
    }
    Ok(DynamicImportTables {
        namespaces,
        import_call_paths,
        per_module_dyn_import_targets,
        program_may_register_loader_hooks,
    })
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
        may_register_loader_hooks(&ctx, &per_module).unwrap()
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

    /// The sites a session keeps answer for the module they were found in, and
    /// an edit that adds an open site is read.
    #[test]
    fn the_fact_is_the_same_from_kept_sites() {
        use super::super::super::pass_results::{Identities, KeptPasses};
        let kept = Arc::new(KeptPasses::default());
        let path = PathBuf::from("/tmp/loader-hook-fact/main.ts");
        let targets = UI.iter().map(|(s, p)| (s.to_string(), p.to_string()));
        let per_module = HashMap::from([(path.clone(), targets.collect())]);
        let build = |source: &str| {
            let ast = perry_parser::parse_typescript(source, "main.ts").expect("parses");
            let mut module = perry_hir::lower_module(&ast, "main", "main.ts").expect("lowers");
            perry_hir::for_each_dynamic_import_mut(&mut module, &mut |expr| {
                if let perry_hir::Expr::DynamicImport { arg, paths, .. } = expr
                    && let perry_hir::Expr::String(spec) = arg.as_ref()
                {
                    *paths = vec![spec.clone()];
                }
            });
            let mut ctx = CompilationContext::new(PathBuf::from("/tmp"));
            ctx.native_modules.insert(path.clone(), module);
            ctx.final_identities = Identities::now(Some(&kept), &ctx.native_modules);
            ctx.pass_results = Some(Arc::clone(&kept));
            ctx
        };
        let closed = "async function f(p: any) { await import(\"./ui.ts\"); }";
        for _ in 0..2 {
            assert!(!may_register_loader_hooks(&build(closed), &per_module).unwrap());
        }
        let ctx = build(closed);
        let sites = &kept.dynamic_imports.sites;
        let identity = ctx.final_identities.get(&path);
        let again = FactsOf::of(Some(sites), &path, identity, || panic!("found before"));
        assert_eq!(again.unwrap().all, [Some("./ui.ts".to_owned())]);
        let open = "async function f(p: any) { await import(\"./ui.ts\"); await import(p); }";
        assert!(may_register_loader_hooks(&build(open), &per_module).unwrap());
        assert!(!may_register_loader_hooks(&build(closed), &per_module).unwrap());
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
        assert!(may_register_loader_hooks(&ctx, &per_module).unwrap());
    }
}
