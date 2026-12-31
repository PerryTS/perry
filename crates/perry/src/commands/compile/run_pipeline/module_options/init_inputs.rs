//! Init-order inputs for one module: the non-entry init prefixes, the path-init
//! anchors and the module's own `__init` dependencies.

use super::*;

/// What the module's `__init` ordering reads: init deps and path anchors.
pub(super) struct InitInputs {
    pub(super) non_entry_module_prefixes: Vec<String>,
    pub(super) deferred_module_prefixes: std::sync::Arc<HashSet<String>>,
    pub(super) nextjs_path_init_modules: Vec<(String, String)>,
    pub(super) lazy_path_init_modules: Vec<(String, String)>,
    pub(super) program_has_tla: bool,
    pub(super) module_graph_has_tla: bool,
    pub(super) module_init_deps: Vec<String>,
    pub(super) module_deferred_init_deps: Vec<(String, bool)>,
}

pub(super) fn collect(
    env: &ModuleOptionsEnv<'_>,
    path: &PathBuf,
    hir_module: &perry_hir::Module,
    is_entry: bool,
) -> InitInputs {
    let ModuleOptionsEnv {
        ctx,
        entry_path,
        modules_reaching_tla,
        non_entry_module_names,
        program_deferred_module_prefixes,
        program_has_worker,
        ..
    } = *env;
    let sanitize_name = perry_codegen::symbol_names::module_prefix;
    // Compute the prefix list of non-entry modules so the
    // entry main can call each `<prefix>__init` in order.
    // The prefix derivation must match what
    // `perry_codegen::compile_module` does internally
    // (sanitize(hir.name)) so the symbols match. LLVM IR
    // identifiers cannot start with a digit, so prefix with
    // `_` if the first character would be one (handles module
    // names like `05_fibonacci.ts`).

    // CRITICAL: iterate `non_entry_module_names` (topologically
    // sorted above) rather than `ctx.native_modules` — the latter
    // is a `BTreeMap<PathBuf, _>` and iterates in alphabetical
    // path order, which silently reverses the dependency order
    // for any project whose leaf modules sort after their
    // dependents (e.g. `types/registry.ts` sorting after
    // `connection.ts`). When that happens, a top-level
    // `registerDefaultCodecs()` call in register-defaults.ts
    // runs BEFORE types/registry.ts's init has set up the
    // `REGISTRY_OIDS` global — the push-site writes to a stale
    // (0.0-initialized) global while the read-site later loads
    // from the real one. Symptom: registry appears empty to
    // every later consumer even though primitives like
    // `let registered = false` look shared (they only need
    // storage, not init-order). Fixes GH #32.
    let non_entry_module_prefixes: Vec<String> = if is_entry {
        non_entry_module_names
            .iter()
            .map(|name| sanitize_name(name))
            .collect()
    } else {
        Vec::new()
    };
    // Issue #753: every module receives the program-wide set of
    // Deferred module prefixes. The entry main filters these
    // out of its eager init call sequence; non-entry modules
    // ignore it. Empty when no module in the program is
    // Deferred (i.e. no dynamic `import()` sites).
    let deferred_module_prefixes = std::sync::Arc::clone(program_deferred_module_prefixes);
    // Next.js wall 54 (part 2): `(absolute_path, prefix)` for every
    // `.next/server/**` runtime module so the entry's `main` can record
    // its `__init` by path (a row of `js_register_path_module_table`). Only the
    // entry emits these; the runtime `require(absolutePath)` shim then
    // triggers the matching module's lazy init on first load.
    let nextjs_path_init_modules: Vec<(String, String)> = if is_entry {
        ctx.native_modules
            .iter()
            // A module is on this list by WHERE it is (a Next.js server
            // module, or a compilePackages module), never by how it is
            // loaded. A Next.js server module on it makes the entry seed
            // `globalThis.AsyncLocalStorage`, which node has only in a
            // Next.js process. A module reached only through `import()`
            // gets its path anchor from the lazy list below.
            .filter(|(p, _)| {
                self::collect_modules::is_nextjs_runtime_module(p)
                        // A `perry.compilePackages` module may be reachable
                        // ONLY through a runtime-computed require (Next's
                        // require-hook aliases `styled-jsx` to its resolved
                        // package directory); without a path-init anchor the
                        // linker dead-strips it and the runtime require dies
                        // with MODULE_NOT_FOUND even though it was compiled.
                        || ctx
                            .compile_package_dirs
                            .iter()
                            .any(|dir| p.starts_with(dir))
            })
            .map(|(p, m)| (p.to_string_lossy().into_owned(), sanitize_name(&m.name)))
            .collect()
    } else {
        Vec::new()
    };
    // A require edge runs its target's init directly, and an `import()`
    // site calls its target's init directly; only a program that can
    // require by path (not closed) needs the anchor of an on-demand or
    // deferred module, and only once it looks a path up: registered lazily.
    // A `_lazyreq_N` require loads through the registry too, and it can run
    // before the init of a target that an ES module also imports (Eager).
    let lazy_path_init_modules: Vec<(String, String)> = if is_entry && !ctx.cjs_closed {
        let required: HashSet<&str> = ctx
            .native_modules
            .values()
            .flat_map(|module| &module.imports)
            .filter(|import| {
                import.specifiers.iter().any(|specifier| match specifier {
                    perry_hir::ImportSpecifier::Default { local }
                    | perry_hir::ImportSpecifier::Namespace { local }
                    | perry_hir::ImportSpecifier::Named { local, .. } => {
                        collect_modules::is_deferred_require_binding(local)
                    }
                })
            })
            .filter_map(|import| import.resolved_path.as_deref())
            .collect();
        ctx.native_modules
            .iter()
            .filter(|(path, module)| {
                matches!(
                    module.init_kind,
                    perry_hir::ModuleInitKind::OnDemand | perry_hir::ModuleInitKind::Deferred
                ) || (*path != entry_path && path.to_str().is_some_and(|p| required.contains(p)))
            })
            .map(|(p, m)| (p.to_string_lossy().into_owned(), sanitize_name(&m.name)))
            .filter(|pair| !nextjs_path_init_modules.contains(pair))
            .collect()
    } else {
        Vec::new()
    };
    // Issue #753: prefixes of this module's static-import +
    // re-export source modules. Worker programs also give the entry a
    // guarded initializer so it can evaluate this graph per thread. The
    // wrapper at
    // `<prefix>__init` calls each dep's `__init` before
    // dispatching to `<prefix>__init_body`; this transitively
    // initializes any Deferred dep reached only through this
    // module's re-export chain. For Eager modules the calls
    // short-circuit on the idempotent guard's first-write
    // check (one load + cmp + cond_br each).
    let program_has_tla = !modules_reaching_tla.is_empty();
    let module_graph_has_tla = modules_reaching_tla.contains(path);
    let mut module_deferred_init_deps = Vec::new();
    let module_init_deps: Vec<String> = if is_entry && !program_has_worker && !program_has_tla {
        Vec::new()
    } else {
        let mut deps: Vec<String> = Vec::new();
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let entry_prefix = ctx
            .native_modules
            .get(entry_path)
            .map(|m| sanitize_name(&m.name));
        let push_dep = |deps: &mut Vec<String>,
                        seen: &mut std::collections::HashSet<String>,
                        prefix: String| {
            if !program_has_tla && Some(&prefix) == entry_prefix.as_ref() {
                return;
            }
            if seen.insert(prefix.clone()) {
                deps.push(prefix);
            }
        };
        for import in &hir_module.imports {
            // `is_deferred_require`: a function-local `require('S')`
            // (lazy in Node). S must NOT chain into this module's init
            // — it inits only when the require shim is actually called.
            if import.is_dynamic
                || import.is_deferred
                || import.type_only
                || import.runtime_erased
                || import.is_deferred_require
            {
                continue;
            }
            if let Some(resolved) = &import.resolved_path {
                let resolved_path = PathBuf::from(resolved);
                if let Some(src_mod) = ctx.native_modules.get(&resolved_path) {
                    push_dep(&mut deps, &mut seen, sanitize_name(&src_mod.name));
                }
            }
        }
        for export in &hir_module.exports {
            let src = match export {
                perry_hir::Export::ExportAll { source } => Some(source.clone()),
                perry_hir::Export::ReExport { source, .. } => Some(source.clone()),
                perry_hir::Export::NamespaceReExport { source, .. } => Some(source.clone()),
                perry_hir::Export::Named { .. } => None,
            };
            if let Some(src) = src
                && let Some((resolved_path, _)) = env.edges.resolve(&src, path)
                && let Some(src_mod) = ctx.native_modules.get(&resolved_path)
            {
                push_dep(&mut deps, &mut seen, sanitize_name(&src_mod.name));
            }
        }
        // Drop init-call back-edges (#6463). `topo_sort_non_entry_modules`
        // breaks import cycles at the back-edge and the eager main
        // sequence runs inits in that order — but the wrapper's nested
        // dep-init calls re-derive the order dynamically at runtime.
        // When the cycle member the sort placed FIRST runs, its broken
        // edge to the member placed second pulled that module's BODY in
        // early, before this module's own body had populated anything.
        // Effect's web.ts died on this: find-my-way-ts
        // internal/router.ts has `import * as Router from "../index.js"`
        // used only in type positions (no `type` keyword, so it is a
        // value edge), forming a cycle index ⇄ internal. The sort
        // correctly placed internal first — matching node's ESM
        // evaluation order from the entry — but internal's wrapper then
        // called index's init, whose body copied
        // `export const make = internal.make` while internal's global
        // was still undefined. `FindMyWay.make` stayed undefined
        // forever: "TypeError: value is not a function" at
        // Layer.launch. Keeping only forward edges (dep positioned
        // before this module) is exactly ESM's behavior of skipping a
        // module already on the evaluation stack. A dep missing from
        // the position map keeps its edge (conservative).
        let init_pos: std::collections::HashMap<String, usize> = non_entry_module_names
            .iter()
            .enumerate()
            .map(|(i, name)| (sanitize_name(name), i))
            .collect();
        //
        // A Deferred dep is the exception (#10278). The back-edge drop is
        // sound only because the entry's eager init loop runs every Eager
        // module in `init_pos` order, so a dep positioned before this
        // module has already initialized by the time this wrapper runs.
        // Deferred modules are filtered OUT of that loop — nothing runs
        // them but a dynamic-import dispatch site or another wrapper — so
        // dropping the edge to one strands it: its body never runs and
        // every export the body assigns at runtime stays undefined. A
        // static `import()` entry into a Deferred cycle reproduced it
        // (`useAssigned()` returned undefined, `obj.method` threw). Keep
        // the edge whenever the dep is Deferred; the `__init` guard
        // already makes the call idempotent and cycle-safe, and it
        // reproduces ESM's order (the partner body runs first, the
        // re-entrant call returns immediately). This cannot perturb the
        // Eager ordering #6463 fixed: a module statically imported by an
        // Eager module is itself statically reachable from the entry, so
        // it is Eager, so this arm never fires for it.
        if !program_has_tla && let Some(&self_pos) = init_pos.get(&sanitize_name(&hir_module.name))
        {
            deps.retain(|dep| {
                deferred_module_prefixes.contains(dep)
                    || init_pos.get(dep).is_none_or(|&p| p < self_pos)
            });
        }
        if program_has_tla {
            let mut ordered = super::super::super::init_order::static_requests(ctx, path);
            // The open CommonJS cache exists before any user module runs.
            // This is the same support edge the synchronous eager driver seeds.
            if is_entry
                && !ctx.cjs_closed
                && let Some(support) = &ctx.cjs_support_path
                && ctx.native_modules.contains_key(support)
            {
                ordered.retain(|(p, _)| p != support);
                ordered.insert(0, (support.clone(), false));
            }
            module_deferred_init_deps = ordered
                .iter()
                .filter_map(|(p, deferred)| Some((ctx.native_modules.get(p)?, *deferred)))
                .map(|(m, deferred)| (sanitize_name(&m.name), deferred))
                .collect();
            // A `defer` request is not an evaluation dependency.
            deps = module_deferred_init_deps
                .iter()
                .filter(|(_, deferred)| !deferred)
                .map(|(prefix, _)| prefix.clone())
                .collect();
        }
        deps
    };
    InitInputs {
        non_entry_module_prefixes,
        deferred_module_prefixes,
        nextjs_path_init_modules,
        lazy_path_init_modules,
        program_has_tla,
        module_graph_has_tla,
        module_init_deps,
        module_deferred_init_deps,
    }
}
