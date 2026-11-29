//! Per-module `CompileOptions` preparation: the import routes, imported
//! classes and program-wide tables one module's codegen reads.

use super::imported_classes::{
    collect_named_class_refs, imported_class_from_hir, imported_object_literal_from_capability,
    proven_this_methods_for_import,
};
use super::*;

/// #5916: how many `export { X } from "src"` hops to follow when resolving an
/// imported name back to the module that actually declares it. Barrel chains in
/// the wild are a handful of levels deep at most; the cap is a belt-and-braces
/// stop so a pathological (or cyclic) re-export graph can never spin forever.
const MAX_REEXPORT_HOPS: usize = 16;

/// The program-wide tables `prepare_module` reads, borrowed from the
/// orchestrator for the length of both preparation passes.
pub(super) struct ModuleOptionsEnv<'a> {
    pub(super) all_module_export_origin_names: &'a BTreeMap<String, BTreeMap<String, String>>,
    pub(super) all_module_exports: &'a BTreeMap<String, BTreeMap<String, String>>,
    pub(super) all_type_aliases: &'a std::sync::Arc<HashMap<String, perry_hir::types::Type>>,
    pub(super) args: &'a CompileArgs,
    pub(super) bundled_extensions: &'a Vec<(PathBuf, String)>,
    pub(super) cjs_namespace_paths: &'a HashSet<PathBuf>,
    pub(super) class_canonical_path: &'a HashMap<usize, String>,
    pub(super) class_proven_this_methods: &'a HashMap<usize, Vec<String>>,
    pub(super) class_proven_this_tower_methods: &'a HashMap<usize, Vec<String>>,
    pub(super) compiled_features: &'a Vec<String>,
    pub(super) ctx: &'a CompilationContext,
    pub(super) deferred_namespace_export_targets: &'a HashMap<(String, String), PathBuf>,
    pub(super) deferred_readiness: &'a HashMap<PathBuf, Vec<String>>,
    pub(super) disable_buffer_fast_path: bool,
    pub(super) dyn_target_paths: &'a HashSet<PathBuf>,
    pub(super) entry_path: &'a PathBuf,
    pub(super) exported_async_funcs: &'a BTreeSet<(String, String)>,
    pub(super) exported_classes: &'a BTreeMap<(String, String), &'a perry_hir::Class>,
    pub(super) exported_enums: &'a BTreeMap<(String, String), Vec<(String, perry_hir::EnumValue)>>,
    pub(super) exported_func_has_rest: &'a BTreeMap<(String, String), bool>,
    pub(super) exported_func_param_counts: &'a BTreeMap<(String, String), usize>,
    pub(super) exported_func_return_types: &'a BTreeMap<(String, String), perry_hir::types::Type>,
    pub(super) exported_func_synthetic_arguments: &'a BTreeSet<(String, String)>,
    pub(super) exported_object_literals:
        &'a BTreeMap<(String, String), perry_codegen::ExportedObjectLiteralCapability>,
    pub(super) exported_return_shapes: &'a BTreeMap<(String, String), &'a perry_hir::Class>,
    pub(super) exported_var_names: &'a BTreeSet<(String, String)>,
    pub(super) ffi_functions: &'a Vec<(
        String,
        Vec<perry_api_manifest::NativeAbiType>,
        perry_api_manifest::NativeAbiType,
    )>,
    pub(super) gc_effects: &'a std::sync::Arc<perry_codegen::GcEffects>,
    pub(super) i18n_snapshot: &'a Option<
        std::sync::Arc<(
            Vec<String>,
            usize,
            usize,
            Vec<String>,
            usize,
            Vec<(String, String)>,
        )>,
    >,
    pub(super) js_module_specifiers: &'a Vec<String>,
    pub(super) namespace_reexport_targets: &'a HashMap<String, BTreeMap<String, PathBuf>>,
    pub(super) native_module_paths_by_prefix: &'a HashMap<String, PathBuf>,
    pub(super) native_provider_installs: &'a Vec<String>,
    pub(super) non_entry_module_names: &'a Vec<String>,
    pub(super) object_literal_method_candidates:
        &'a std::sync::Arc<HashMap<String, Vec<perry_codegen::ObjectLiteralMethodCandidate>>>,
    pub(super) opt_report_format: Option<OptReportFormat>,
    pub(super) per_module_dyn_import_targets: &'a HashMap<PathBuf, HashMap<String, String>>,
    pub(super) per_module_namespace_entries:
        &'a HashMap<PathBuf, Vec<perry_codegen::NamespaceEntry>>,
    pub(super) program_deferred_module_prefixes: &'a std::sync::Arc<HashSet<String>>,
    pub(super) program_has_thread_agents: bool,
    pub(super) program_has_worker: bool,
    pub(super) program_is_synchronous: bool,
    pub(super) target: &'a Option<String>,
    pub(super) thread_literal_module_prefixes: &'a Vec<String>,
    pub(super) verify_native_regions: bool,
}

pub(super) fn prepare_module(
    env: &ModuleOptionsEnv<'_>,
    path: &PathBuf,
    hir_module: &perry_hir::Module,
    contracts_only: bool,
) -> Result<perry_codegen::CompileOptions, String> {
    let ModuleOptionsEnv {
        all_module_export_origin_names,
        all_module_exports,
        all_type_aliases,
        args,
        bundled_extensions,
        cjs_namespace_paths,
        class_canonical_path,
        class_proven_this_methods,
        class_proven_this_tower_methods,
        compiled_features,
        ctx,
        deferred_namespace_export_targets,
        deferred_readiness,
        disable_buffer_fast_path,
        dyn_target_paths,
        entry_path,
        exported_async_funcs,
        exported_classes,
        exported_enums,
        exported_func_has_rest,
        exported_func_param_counts,
        exported_func_return_types,
        exported_func_synthetic_arguments,
        exported_object_literals,
        exported_return_shapes,
        exported_var_names,
        ffi_functions,
        gc_effects,
        i18n_snapshot,
        js_module_specifiers,
        namespace_reexport_targets,
        native_module_paths_by_prefix,
        native_provider_installs,
        non_entry_module_names,
        object_literal_method_candidates,
        opt_report_format,
        per_module_dyn_import_targets,
        per_module_namespace_entries,
        program_deferred_module_prefixes,
        program_has_thread_agents,
        program_has_worker,
        program_is_synchronous,
        target,
        thread_literal_module_prefixes,
        verify_native_regions,
    } = *env;
    let sanitize_name = perry_codegen::symbol_names::module_prefix;
    let is_entry = path == entry_path;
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
    let deferred_module_prefixes = std::sync::Arc::clone(&program_deferred_module_prefixes);
    // Next.js wall 54 (part 2): `(absolute_path, prefix)` for every
    // `.next/server/**` runtime module so the entry's `main` can record
    // its `__init` address by path (`js_register_path_init`). Only the
    // entry emits these; the runtime `require(absolutePath)` shim then
    // triggers the matching module's lazy init on first load.
    let nextjs_path_init_modules: Vec<(String, String)> = if is_entry {
        ctx.native_modules
            .iter()
            // A module is on this list by WHERE it is (a Next.js server
            // module, or a compilePackages module), never by how it is
            // loaded: a non-empty list makes the entry seed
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
    let lazy_path_init_modules: Vec<(String, String)> = if is_entry && !ctx.cjs_closed {
        ctx.native_modules
            .iter()
            .filter(|(_, module)| {
                matches!(
                    module.init_kind,
                    perry_hir::ModuleInitKind::OnDemand | perry_hir::ModuleInitKind::Deferred
                )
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
    let program_has_tla = ctx.native_modules.values().any(|m| m.has_top_level_await);
    let module_graph_has_tla = super::super::init_order::graph_has_tla(&ctx, path);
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
            if let Some(src) = src {
                if let Some((resolved_path, _)) = resolve_import_with_context(&src, path, &ctx) {
                    if let Some(src_mod) = ctx.native_modules.get(&resolved_path) {
                        push_dep(&mut deps, &mut seen, sanitize_name(&src_mod.name));
                    }
                }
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
        if !program_has_tla {
            if let Some(&self_pos) = init_pos.get(&sanitize_name(&hir_module.name)) {
                deps.retain(|dep| {
                    deferred_module_prefixes.contains(dep)
                        || init_pos.get(dep).map_or(true, |&p| p < self_pos)
                });
            }
        }
        if program_has_tla {
            // A `defer` request is not an evaluation dependency: the
            // scheduler must not run the provider before this body. The
            // readiness walk still sees the edge.
            let mut ordered = super::super::init_order::static_evaluation_paths(&ctx, path);
            // The open CommonJS cache exists before any user module runs.
            // This is the same support edge the synchronous eager driver seeds.
            if is_entry && !ctx.cjs_closed {
                if let Some(support) = &ctx.cjs_support_path {
                    if ctx.native_modules.contains_key(support) {
                        ordered.retain(|p| p != support);
                        ordered.insert(0, support.clone());
                    }
                }
            }
            deps = ordered
                .iter()
                .filter_map(|p| ctx.native_modules.get(p))
                .map(|m| sanitize_name(&m.name))
                .collect();
        }
        deps
    };
    // Build import → source-prefix table for cross-module
    // ExternFuncRef calls. For each Named import in this
    // module, look up the source module's HIR by resolved
    // path and capture its name. The LLVM codegen uses this
    // to generate `perry_fn_<source_prefix>__<name>`.
    let mut import_function_prefixes: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    // Issue #5621: ergonomic camelCase binding → snake_case
    // `js_<pkg>_*` FFI symbol. A `perry.nativeLibrary` package may
    // expose spec-faithful camelCase exports (`requestAdapter`)
    // over its manifest symbols (`js_webgpu_request_adapter`). When
    // a specifier matches a manifest function via the standard
    // `js_<pkg>_<snake>` ⇒ camelCase derivation (rather than a
    // byte-for-byte name match), we skip the wrapper registration
    // below AND record the alias here so the call site
    // (`lower_call`) rewrites the binding to its manifest symbol.
    let mut import_function_ffi_aliases: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    // Issue #678: parallel to `import_function_prefixes`. When the
    // import traverses a re-export rename (`export { default as render
    // } from './render.js'`), the consumer sees `render` but the
    // origin module emits the symbol with its own export name
    // (`default`). This map captures the consumer-name → origin-name
    // override so every `perry_fn_<src>__<suffix>` construction site
    // can pick the right suffix. Absent entries (the common case)
    // mean no rename — the consumer name is the origin name.
    let mut import_function_origin_names: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    // Issue #678 followup: imports landing in `ModuleKind::Interpreted`
    // (V8 fallback). The codegen probes this map BEFORE
    // `perry_fn_<src>__<name>` symbol formation and routes hits
    // through `js_call_v8_export(specifier, name, args, argc)`.
    // Pre-fix, V8-backed imports were silently dropped from
    // `import_function_prefixes`, so the consumer's call
    // emitted a bare `call double @<name>` against an
    // undefined symbol — every `import { render } from "ink"`
    // (or similar where the package fell back to V8) failed at
    // link time with `Undefined symbols: _perry_fn_..._render`.
    let mut import_function_v8_specifiers: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    // Issue #841: named-import → (submodule_key, exported_name)
    // for the five recognized Node submodules with no perry-stdlib
    // backing. Populated by a dedicated pass below; consumed by
    // codegen's `Expr::ExternFuncRef` value-form catch-all.
    let mut import_function_node_submodule: std::collections::HashMap<String, (String, String)> =
        std::collections::HashMap::new();
    // Issue #841 companion: local-namespace → submodule_key for
    // `import * as ns from "node:<submod>"`.
    let mut namespace_node_submodules: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    // Issue #678 followup (namespace branch): local-namespace →
    // V8 module specifier for `import * as ns from "<v8-module>"`.
    // Populated in the V8-imports pass below at the same site that
    // would otherwise no-op on `ImportSpecifier::Namespace`. Used
    // by codegen's StaticMethodCall / namespace-member-call
    // lowering to route `ns.member(args)` through
    // `js_call_v8_export` when nothing else seeded
    // `import_function_prefixes` for the member.
    let mut namespace_v8_specifiers: std::collections::HashMap<String, String> =
        std::collections::HashMap::new();
    // Issue #680: per-namespace member resolution. Disambiguates
    // `random.make` vs `tracer.make` when multiple namespaces
    // export the same member name. Keyed by `(namespace_local,
    // member_name)` → `source_prefix`.
    let mut namespace_member_prefixes: std::collections::HashMap<(String, String), String> =
        std::collections::HashMap::new();
    // Issue #5924 (companion to #680/#678): per-namespace origin-name
    // resolution. `import_function_origin_names` is flat (keyed by
    // bare member name), so when two namespaces imported into the
    // same file both have a member with the same name and only ONE
    // of them is a re-export rename, the rename's origin-name
    // override clobbers the other namespace's (correct, unrenamed)
    // suffix. Keyed by `(namespace_local, member_name)` →
    // `origin_name`, mirroring `namespace_member_prefixes`.
    let mut namespace_member_origin_names: std::collections::HashMap<(String, String), String> =
        std::collections::HashMap::new();
    let mut namespace_imports: Vec<String> = Vec::new();
    let mut deferred_namespace_imports = std::collections::HashSet::new();
    let mut namespace_source_prefixes = HashMap::new();
    // #7189: members of a namespace whose value is ITSELF a module
    // namespace, from `export * as ns from "./m.ts"` in the imported
    // module. They resolve to `@__perry_ns_<target>` rather than to a
    // `perry_fn_<mod>__<name>` symbol, because no such symbol exists —
    // the member is a whole module, not a binding in one.
    let mut cjs_interop_namespaces: HashSet<String> = HashSet::new();
    let mut namespace_member_nested: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();
    let mut imported_classes: Vec<perry_codegen::ImportedClass> = Vec::new();
    // Lexical bindings exist before any import metadata is scanned.
    // Only implicit flat class metadata yields to them; explicit namespace
    // routes must never be discarded because their origin was also seen
    // by the implicit scan.
    let specifier_bound_names =
        super::super::class_imports::explicit_import_names(&hir_module.imports);
    let mut imported_enums: Vec<(String, Vec<(String, perry_hir::EnumValue)>)> = Vec::new();
    let mut imported_async_set: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut imported_param_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    let mut imported_return_types: std::collections::HashMap<String, perry_hir::types::Type> =
        std::collections::HashMap::new();
    // Issue #608 — set of imported function names whose source-side
    // signature has a trailing `...rest` parameter. Built alongside
    // `imported_param_counts` from the source module's
    // `exported_func_has_rest` table; consulted by the cross-module
    // call site in `lower_call.rs` to bundle trailing args into a
    // single rest array. Sparse set (only `true` entries stored).
    let mut imported_has_rest: std::collections::HashSet<String> = std::collections::HashSet::new();
    // #1816: imported functions whose trailing param is the synthesized
    // `arguments` rest — the cross-module call must bundle ALL args into
    // it, not just trailing. Built alongside `imported_has_rest`.
    let mut imported_synthetic_arguments: std::collections::HashSet<String> =
        std::collections::HashSet::new();
    let mut imported_vars: std::collections::HashSet<String> = std::collections::HashSet::new();

    // Issue #629: register namespace imports BEFORE the main
    // resolution loop so unresolved-source bindings still flow
    // to the codegen's `namespace_imports` set. Without this,
    // the early `continue` for unresolved imports below means
    // `import * as fsp from "node:fs/promises"` (when
    // fs/promises has no perry-stdlib backing) leaves `fsp`
    // off the namespace list — the catch-all in
    // `Expr::ExternFuncRef` then returns TAG_TRUE and
    // `typeof fsp === "boolean"`. Registering here lets the
    // catch-all route through `js_unresolved_namespace_stub`
    // (typeof "object", missing properties → undefined).
    //
    // Issue #684: skip WHOLE-DECL type-only imports
    // (`import type * as X from "..."`). They're erased at
    // runtime — the local binding never appears in any
    // value-position expression, so registering it as a
    // namespace would only widen the per-namespace member
    // map below. Per-specifier type-only (`import { type Foo,
    // bar }`) is still handled because the same import has
    // value specifiers; the whole-decl flag is the one that
    // makes the entire import a no-op.
    // Names this module binds by a named or default import. A bare call
    // of one of them means that import, so a namespace import's member of
    // the same name must not enter the flat maps below: effect's
    // Schema.ts imports `{ format }` from Formatter.ts (2 params) and
    // `* as Duration_` (whose `format` takes 1); the member's flat entry
    // overwrote the arity and `format(source)` lost its `undefined`
    // padding, so `options` read a stale register.
    let mut bound_import_locals: std::collections::HashSet<&str> = std::collections::HashSet::new();
    for import in &hir_module.imports {
        if import.type_only || import.runtime_erased {
            continue;
        }
        for spec in &import.specifiers {
            match spec {
                perry_hir::ImportSpecifier::Namespace { local } => {
                    if !namespace_imports.contains(local) {
                        namespace_imports.push(local.clone());
                    }
                }
                perry_hir::ImportSpecifier::Named { local, .. }
                | perry_hir::ImportSpecifier::Default { local } => {
                    bound_import_locals.insert(local.as_str());
                }
            }
        }
    }

    for import in &hir_module.imports {
        if import.module_kind != perry_hir::ModuleKind::NativeCompiled {
            continue;
        }
        let resolved_path = match &import.resolved_path {
            Some(p) => p,
            None => continue,
        };
        let resolved_path_str = resolved_path.clone();
        let source_module = ctx
            .native_modules
            .iter()
            .find(|(p, _)| p.to_string_lossy() == *resolved_path)
            .map(|(_, m)| m);
        let source_prefix = match &source_module {
            Some(m) => sanitize_name(&m.name),
            None => continue,
        };
        // A whole-declaration `import type` contributes no runtime
        // binding or init edge (#684), but a named class annotation
        // may still carry useful producer-authored field metadata.
        // Attach only that exact class when its defining module is
        // already present in the value-reachable graph. Do not touch
        // function/namespace maps, imported vars, native libraries,
        // or module-init dependencies: those were the collision and
        // phantom-load hazards #684 removed.
        if import.type_only || import.runtime_erased {
            for spec in &import.specifiers {
                let perry_hir::ImportSpecifier::Named { imported, local } = spec else {
                    continue;
                };
                let key = (resolved_path_str.clone(), imported.clone());
                let Some(class) = exported_classes.get(&key) else {
                    continue;
                };
                let origin_path = all_module_exports
                    .get(&resolved_path_str)
                    .and_then(|exports| exports.get(imported))
                    .cloned()
                    .unwrap_or_else(|| resolved_path_str.clone());
                let effective_prefix = if origin_path != resolved_path_str {
                    compute_module_prefix(
                        &origin_path,
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    )
                } else {
                    source_prefix.clone()
                };
                let class_prefix = canonical_class_source_prefix(
                    class,
                    &class_canonical_path,
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                    &effective_prefix,
                );
                let local_alias = (local != &class.name).then(|| local.clone());
                let duplicate = imported_classes.iter().any(|existing| {
                    existing.name == class.name
                        && existing.local_alias.as_ref() == local_alias.as_ref()
                        && existing.source_prefix == class_prefix
                });
                if !duplicate {
                    imported_classes.push(imported_class_from_hir(
                        class,
                        class_prefix,
                        local_alias,
                        proven_this_methods_for_import(class, &class_proven_this_methods),
                        proven_this_methods_for_import(class, &class_proven_this_tower_methods),
                    ));
                }
            }
            continue;
        }
        // PerryTS/storekit#1: when the import source is a package that
        // declares `perry.nativeLibrary` (e.g. `@perryts/storekit`),
        // its `.ts` source is a wrapper holding ambient `export
        // declare function` signatures — the real implementation lives
        // in the linked static library. There is no Perry wrapper
        // symbol `perry_fn_<src>__<name>` for the source to emit, so
        // registering the FFI specifier in `import_function_prefixes`
        // would route the caller through an undefined wrapper and
        // fail at link time. The per-specifier skip below lets
        // `lower_call.rs` fall through to the FFI-manifest path
        // (consults `ctx.ffi_signatures`, emits the call against the
        // FFI symbol declared in `package.json :: perry.nativeLibrary.
        // functions` plus a matching `declare external`).
        let native_library_for_import = ctx
            .native_libraries
            .iter()
            .find(|nl| nl.module == import.source);

        for spec in &import.specifiers {
            // Handle namespace imports (import * as X).
            //
            // Issue #4872: a DEFAULT import of a compiled module that
            // has NO `default` export gets the same treatment. The
            // CJS wrap lowers every `require('X')` to `import _req_N
            // from 'X'`; when X resolves to an ESM barrel with only
            // named exports (rxjs's src/index.ts, uid's index.mjs) or
            // to a type-only interface surface with no exports at all
            // (nestjs dist `*.interface.js`), there is no
            // `perry_fn_<src>__default` symbol for the consumer to
            // bind — the old fall-through registered the local as a
            // callable function import and the link died on
            // `__perry_wrap_perry_fn_<src>__default`. Node's
            // `require(esm)` semantics hand back the module namespace
            // object, so route the local through the namespace
            // machinery: member reads resolve per-export to origin
            // symbols, and a whole-value read materializes the
            // namespace object (empty for zero-export modules).
            let namespace_like_local: Option<&String> = match spec {
                perry_hir::ImportSpecifier::Namespace { local } => Some(local),
                perry_hir::ImportSpecifier::Default { local }
                    if !all_module_exports
                        .get(&resolved_path_str)
                        .is_some_and(|exports| exports.contains_key("default")) =>
                {
                    Some(local)
                }
                _ => None,
            };
            if let Some(local) = namespace_like_local {
                if import.is_deferred {
                    deferred_namespace_imports.insert(local.clone());
                }
                namespace_imports.push(local.clone());
                namespace_source_prefixes.insert(
                    local.clone(),
                    compute_module_prefix(
                        &resolved_path_str,
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    ),
                );
                // Issue #6586: a namespace import of a CommonJS module
                // whose `module.exports` value is itself the export
                // (`module.exports = function equal(){}`, no
                // `__esModule` marker) is TypeScript's
                // esModuleInterop=false interop — `import * as equal
                // from "fast-deep-equal"` binds `equal` to the whole
                // `require()` result (the default export), so a DIRECT
                // call `equal(a, b)` is a call OF that value. ajv's
                // `lib/compile/resolve.ts` does exactly this for
                // `fast-deep-equal` and `json-schema-traverse`, and
                // fast-json-stringify pulls ajv in. The CJS wrap emits
                // the value under the module's `default` symbol, but the
                // namespace binding had no `import_function_prefixes`
                // entry, so the direct call fell through to a bare
                // `equal` extern and the link died with
                // `Undefined symbols: "_equal"`. Wire the whole-value
                // binding to the `default` export exactly like a Default
                // specifier does below (member reads `ns.foo` are keyed
                // per-namespace via `namespace_member_prefixes` and are
                // unaffected). Only genuine namespace imports of a module
                // that actually HAS a `default` export qualify — the
                // #4872 default-import-of-a-named-only-barrel case that
                // also lands here has no `default` and is skipped.
                if matches!(spec, perry_hir::ImportSpecifier::Namespace { .. }) {
                    if let Some(default_origin_path) = all_module_exports
                        .get(&resolved_path_str)
                        .and_then(|exports| exports.get("default"))
                        .cloned()
                    {
                        let default_prefix = compute_module_prefix(
                            &default_origin_path,
                            &ctx.project_root,
                            &ctx.module_prefix_overrides,
                        );
                        let default_suffix = all_module_export_origin_names
                            .get(&resolved_path_str)
                            .and_then(|m| m.get("default"))
                            .cloned()
                            .unwrap_or_else(|| "default".to_string());
                        import_function_prefixes
                            .entry(local.clone())
                            .or_insert(default_prefix.clone());
                        import_function_origin_names
                            .entry(local.clone())
                            .or_insert(default_suffix.clone());
                        // The metadata maps are keyed by
                        // (declaring-path, exported-name); the default
                        // is declared at `default_origin_path` under
                        // `default_suffix` (== "default" unless a
                        // re-export renamed it).
                        let key = (default_origin_path.clone(), default_suffix);
                        // A CJS `module.exports = <expr>` becomes a
                        // var-shaped default: a value binding emitted as
                        // a zero-arg getter. A direct call must fetch the
                        // closure via that getter and THEN invoke it with
                        // the args (`js_closure_callN`), so mark the local
                        // as an imported var — otherwise the call site
                        // treats the getter's return value AS the call
                        // result and `equal(1, 1)` yields the function
                        // itself instead of `true`. Mirrors the
                        // Default-import var classification below.
                        if exported_var_names.contains(&key)
                            || exported_var_names
                                .contains(&(resolved_path_str.clone(), "default".to_string()))
                        {
                            imported_vars.insert(local.clone());
                        }
                        // A non-var-shaped default — a `module.exports =
                        // function foo(){}` static-function or a
                        // `module.exports = class Foo{}` — is called /
                        // instantiated through the direct
                        // `perry_fn_<mod>__default` symbol, so it needs
                        // the same arity / rest / synthetic-arguments /
                        // return-type / async / class / enum metadata the
                        // Default specifier propagates below. Without it a
                        // rest-param default mis-bundles its trailing args
                        // and a class default has no ImportedClass entry
                        // (so `new ns()` can't resolve). Key everything by
                        // the namespace LOCAL, the name the consumer's
                        // ExternFuncRef carries.
                        if let Some(&param_count) = exported_func_param_counts.get(&key) {
                            imported_param_counts.insert(local.clone(), param_count);
                        }
                        if exported_func_has_rest.get(&key).copied().unwrap_or(false) {
                            imported_has_rest.insert(local.clone());
                        }
                        if exported_func_synthetic_arguments.contains(&key) {
                            imported_synthetic_arguments.insert(local.clone());
                        }
                        if let Some(return_type) = exported_func_return_types.get(&key) {
                            imported_return_types.insert(local.clone(), return_type.clone());
                        }
                        if exported_async_funcs.contains(&key) {
                            imported_async_set.insert(local.clone());
                        }
                        if let Some(class) = exported_classes.get(&key) {
                            let class_prefix = canonical_class_source_prefix(
                                class,
                                &class_canonical_path,
                                &ctx.project_root,
                                &ctx.module_prefix_overrides,
                                &default_prefix,
                            );
                            imported_classes.push(imported_class_from_hir(
                                class,
                                class_prefix,
                                Some(local.clone()),
                                proven_this_methods_for_import(class, &class_proven_this_methods),
                                proven_this_methods_for_import(
                                    class,
                                    &class_proven_this_tower_methods,
                                ),
                            ));
                        }
                        if let Some(members) = exported_enums.get(&key) {
                            imported_enums.push((local.clone(), members.clone()));
                        }
                    }
                }
                // Register all exports from the source module
                if let Some(exports) = all_module_exports.get(&resolved_path_str) {
                    for (export_name, origin_path) in exports {
                        if perry_hir::is_cjs_record_export(export_name) {
                            continue;
                        }
                        let origin_prefix = compute_module_prefix(
                            origin_path,
                            &ctx.project_root,
                            &ctx.module_prefix_overrides,
                        );
                        // #10945: a namespace member enters the FLAT maps below only as a
                        // best-effort fallback for a bare-name call (#5927). A bare name that is a
                        // global intrinsic (`Array`, `Map`, `Request`, ...) never means the member in
                        // an importer that did not import it by name, and an entry here makes the
                        // importer's `new Array(n)` construct the member instead (`lower_new`'s
                        // `user_owns_construction`) -- effect's `Array.ts` exports
                        // `const Array = globalThis.Array`. Same rule #10356 applies to implicitly
                        // registered classes. The per-namespace entries are kept, so `ns.Array`
                        // still resolves.
                        let flat =
                            !perry_hir::analysis::is_global_intrinsic_value_name(export_name)
                                && !bound_import_locals.contains(export_name.as_str());
                        // Issue #5927: namespace members are a
                        // best-effort fallback in the flat
                        // `import_function_prefixes` map — the
                        // authoritative lookup for genuine
                        // namespace-member accesses is the
                        // per-namespace `namespace_member_prefixes`
                        // map populated unconditionally below. Use
                        // `or_insert` (never overwrite) so a PLAIN
                        // named import of the same bare name (which
                        // has NO other resolution path — a bare
                        // call has no namespace to scope against)
                        // always wins the flat map, regardless of
                        // which import statement is processed
                        // first. Pre-fix, `import { omit } from
                        // "remeda"` in the same file as `import {
                        // Context } from "effect"` (where
                        // effect's Context.ts also exports `omit`)
                        // meant whichever import was LATER in
                        // source order silently overwrote the
                        // other's flat-map entry — opencode's
                        // `provider.ts` has `Context` imported
                        // after `omit`, so `omit(...)` (a bare
                        // remeda call) resolved against
                        // `Context.ts`'s prefix instead of
                        // remeda's chunk.
                        if flat {
                            import_function_prefixes
                                .entry(export_name.clone())
                                .or_insert_with(|| origin_prefix.clone());
                        }
                        // Issue #678: surface origin-name overrides
                        // for namespace-imported members too. A
                        // member reached via a re-export rename
                        // (`export { default as foo }`) needs the
                        // codegen to call `perry_fn_<origin>__default`
                        // when the consumer writes `ns.foo()`.
                        let resolved_origin_name = all_module_export_origin_names
                            .get(&resolved_path_str)
                            .and_then(|m| m.get(export_name))
                            .cloned();
                        if let Some(ref origin_name) = resolved_origin_name {
                            if flat && origin_name != export_name {
                                // Issue #5927: same `or_insert`
                                // rationale as `import_function_prefixes`
                                // above — never let a namespace
                                // member's origin-name rename
                                // overwrite a plain import's entry.
                                import_function_origin_names
                                    .entry(export_name.clone())
                                    .or_insert_with(|| origin_name.clone());
                            }
                        }
                        // Issue #5924: unconditionally register every
                        // member under the per-namespace key —
                        // mirrors `namespace_member_prefixes` below,
                        // which is also populated for every export,
                        // not just renamed ones. A *sparse* map here
                        // (only renamed members) would still force a
                        // fallback to the flat
                        // `import_function_origin_names` for
                        // unrenamed members, and that flat entry may
                        // belong to a DIFFERENT namespace imported
                        // into the same file. Storing every member's
                        // resolved suffix (renamed or not) lets the
                        // consumer treat a namespace hit as
                        // authoritative and never fall through.
                        namespace_member_origin_names.insert(
                            (local.clone(), export_name.clone()),
                            resolved_origin_name
                                .clone()
                                .unwrap_or_else(|| export_name.clone()),
                        );
                        // Issue #680: also register under the
                        // per-namespace key so `random.make` and
                        // `tracer.make` can be disambiguated.
                        namespace_member_prefixes
                            .insert((local.clone(), export_name.clone()), origin_prefix.clone());

                        let key = (origin_path.clone(), export_name.clone());
                        let scoped_func_key =
                            perry_codegen::namespace_member_func_key(local, export_name);
                        if let Some(&param_count) = exported_func_param_counts.get(&key) {
                            if flat {
                                imported_param_counts.insert(export_name.clone(), param_count);
                            }
                            imported_param_counts.insert(scoped_func_key.clone(), param_count);
                        }
                        if exported_func_has_rest.get(&key).copied().unwrap_or(false) {
                            if flat {
                                imported_has_rest.insert(export_name.clone());
                            }
                            imported_has_rest.insert(scoped_func_key.clone());
                        }
                        if exported_func_synthetic_arguments.contains(&key) {
                            if flat {
                                imported_synthetic_arguments.insert(export_name.clone());
                            }
                            imported_synthetic_arguments.insert(scoped_func_key);
                        }
                        // Issue #636: namespace-imported vars must
                        // route through the zero-arg getter at
                        // call sites (`ns.fn(args)` where `fn` is a
                        // `let`/`const` binding holding a closure
                        // — the canonical `export const make = (s)
                        // => ...` shape). Without this, the codegen
                        // falls through to the direct-call path
                        // which treats the getter's return value
                        // as the call result instead of invoking
                        // the closure with `args`. Mirrors the
                        // named-import branch at the var-detection
                        // arm below. The key is namespace-qualified:
                        // a flat `make` entry lets one namespace's
                        // variable export misclassify another
                        // namespace's declared function as a getter.
                        //
                        // Issue #4841: when the namespace member is a
                        // re-export of a CJS submodule's `default`
                        // (`import sfy from './sfy'; export { sfy }`,
                        // where `./sfy` is `module.exports = function`),
                        // the origin module records the var under its
                        // "default" suffix — NOT the consumer-visible
                        // member name. Probe both keys (mirrors the
                        // named-import arm) so the var-vs-function
                        // classification fires; otherwise `ns.sfy` takes
                        // the function path and wraps the default getter
                        // in a singleton closure, so `ns.sfy(args)`
                        // RETURNS the function value instead of being it
                        // (Stripe's `qs.stringify(...)` returned the qs
                        // function ⇒ `.replace is not a function`).
                        let origin_key_under_origin_name = resolved_origin_name
                            .as_ref()
                            .map(|n| (origin_path.clone(), n.clone()));
                        if exported_var_names.contains(&key)
                            || origin_key_under_origin_name
                                .as_ref()
                                .map(|k| exported_var_names.contains(k))
                                .unwrap_or(false)
                        {
                            imported_vars.insert(perry_codegen::namespace_member_var_key(
                                local,
                                export_name,
                            ));
                        }
                        // #9285: re-export renames keep the class
                        // metadata under its origin name (`Child`), not
                        // the namespace-visible alias (`PublicChild`).
                        // The var path above already consults this
                        // origin key; class registration must do the
                        // same or `new ns.PublicChild(arg)` falls
                        // through to a function wrapper and never runs
                        // the class constructor.
                        let imported_class = exported_classes.get(&key).or_else(|| {
                            origin_key_under_origin_name
                                .as_ref()
                                .and_then(|origin_key| exported_classes.get(origin_key))
                        });
                        if let Some(class) = imported_class {
                            let class_prefix = canonical_class_source_prefix(
                                class,
                                &class_canonical_path,
                                &ctx.project_root,
                                &ctx.module_prefix_overrides,
                                &origin_prefix,
                            );
                            let local_alias = if export_name == &class.name {
                                None
                            } else {
                                Some(export_name.clone())
                            };
                            let mut imported_class = imported_class_from_hir(
                                class,
                                class_prefix,
                                local_alias,
                                proven_this_methods_for_import(class, &class_proven_this_methods),
                                proven_this_methods_for_import(
                                    class,
                                    &class_proven_this_tower_methods,
                                ),
                            );
                            // A namespace member is reachable only as
                            // `local.export_name`; it is not a lexical
                            // binding named `export_name`. Keeping that
                            // ownership explicit prevents same-named
                            // classes from replacing direct imports.
                            imported_class.namespace = Some(local.clone());
                            imported_classes.push(imported_class);
                        }
                        // Enums likewise: `local.Kind.Value` is a runtime
                        // property read, so no `Kind` enum binding (#13030).
                    }
                }
                // Namespace aliases also participate in
                // `all_module_exports`, so repeat this after the
                // ordinary walk and let the TARGET prefix win over the
                // declaring barrel's prefix.
                if let Some(nested) = namespace_reexport_targets.get(&resolved_path_str) {
                    for (alias, target_path) in nested {
                        let target_prefix = compute_module_prefix(
                            &target_path.to_string_lossy(),
                            &ctx.project_root,
                            &ctx.module_prefix_overrides,
                        );
                        namespace_member_prefixes
                            .insert((local.clone(), alias.clone()), target_prefix);
                        namespace_member_nested.insert((local.clone(), alias.clone()));
                    }
                }
                if source_module.is_some_and(|module| is_wrapped_cjs(module)) {
                    if ctx.bun_platform {
                        cjs_interop_namespaces.insert(local.clone());
                    }
                    let default_prefix = compute_module_prefix(
                        &resolved_path_str,
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    );
                    let default_is_var = all_module_exports
                        .get(&resolved_path_str)
                        .and_then(|exports| exports.get("default"))
                        .is_some_and(|origin_path| {
                            let origin_name = all_module_export_origin_names
                                .get(&resolved_path_str)
                                .and_then(|names| names.get("default"))
                                .cloned()
                                .unwrap_or_else(|| "default".to_string());
                            exported_var_names.contains(&(origin_path.clone(), origin_name))
                        })
                        || exported_var_names
                            .contains(&(resolved_path_str.clone(), "default".to_string()));
                    // CJS namespace exotic objects expose both names
                    // as aliases of the evaluated exports object. The
                    // per-namespace origin map makes `module.exports`
                    // call the existing `default` getter rather than a
                    // nonexistent dotted symbol.
                    for member in ["default", "module.exports"] {
                        namespace_member_prefixes
                            .insert((local.clone(), member.to_string()), default_prefix.clone());
                        namespace_member_origin_names
                            .insert((local.clone(), member.to_string()), "default".to_string());
                        import_function_prefixes
                            .entry(member.to_string())
                            .or_insert_with(|| default_prefix.clone());
                        import_function_origin_names
                            .entry(member.to_string())
                            .or_insert_with(|| "default".to_string());
                        if member == "module.exports" || default_is_var {
                            imported_vars
                                .insert(perry_codegen::namespace_member_var_key(local, member));
                        }
                    }
                }
                continue;
            }

            let (local_name, exported_name) = match spec {
                perry_hir::ImportSpecifier::Named { imported, local } => {
                    (local.clone(), imported.clone())
                }
                perry_hir::ImportSpecifier::Default { local } => {
                    (local.clone(), "default".to_string())
                }
                perry_hir::ImportSpecifier::Namespace { .. } => unreachable!(),
            };

            // PerryTS/storekit#1 + #5621: skip the wrapper-fn
            // registration when this specifier names an FFI function
            // declared in the source package's
            // `perry.nativeLibrary.functions` manifest. The source
            // `.ts` is ambient and has no Perry wrapper for the linker
            // to resolve, so the FFI-manifest path in `lower_call.rs`
            // must win. Two binding conventions route here:
            //   1. Exact match — the binding name IS the symbol
            //      (`js_storekit_load_products`, raw ambient style).
            //   2. Ergonomic camelCase (#5621) — the binding
            //      (`requestAdapter`) is the `js_<pkg>_<snake>` ⇒
            //      camelCase derivation of the symbol. Record the alias
            //      (keyed by the *local* binding, since call sites see
            //      the local name) so the call site rewrites it; exact
            //      matches need no alias.
            if let Some(nl) = native_library_for_import {
                let exact_symbol = nl
                    .functions
                    .iter()
                    .find(|f| f.name == exported_name)
                    .map(|f| f.name.clone());
                // Issue #6715: a REAL module export wins over a derived
                // ergonomic alias. The `js_<pkg>_<snake>` ⇒ camelCase
                // routing (#5621) is a convenience for packages whose
                // `.ts` only holds ambient `export declare function`
                // signatures (no body) — those are skipped at lowering
                // (`module_decl.rs`: `body.is_none()`), so they never
                // enter `all_module_exports`. But the documented wrapper
                // convention (native-extensions.md) is an ambient
                // `declare function js_<pkg>_speak(...)` PLUS a real
                // `export async function speak(...)` that transforms args
                // and calls the FFI symbol. When such a wrapper's name
                // collides with a manifest symbol's derived alias
                // (`js_speech_speak` → `speak`), the alias must NOT
                // shadow it — the import binds to the wrapper, which the
                // module emits a `perry_fn_<pkg>__speak` symbol for and
                // the fall-through named-import path registers below.
                // Only genuine, implemented value exports land here, so
                // ambient-declare-only packages keep the #5621 routing.
                let has_genuine_module_export = all_module_exports
                    .get(&resolved_path_str)
                    .is_some_and(|exports| exports.contains_key(&exported_name));
                // Collect ALL ergonomic matches so an ambiguous manifest
                // (two symbols deriving the same camelCase binding) is
                // rejected rather than silently bound to the first.
                let ergonomic_matches: Vec<String> =
                    if exact_symbol.is_some() || has_genuine_module_export {
                        Vec::new()
                    } else {
                        nl.functions
                            .iter()
                            .filter(|f| {
                                ergonomic_export_alias(&nl.module, &f.name).as_deref()
                                    == Some(exported_name.as_str())
                            })
                            .map(|f| f.name.clone())
                            .collect()
                    };
                if ergonomic_matches.len() > 1 {
                    return Err(format!(
                        "native library `{}` has ambiguous ergonomic exports for \
                             `{}`: the manifest symbols {:?} all derive the same \
                             camelCase binding. Rename the symbols so each derives a \
                             distinct binding, or import one by its raw `js_*` name.",
                        nl.module, exported_name, ergonomic_matches
                    ));
                }
                let matched_symbol = exact_symbol.or_else(|| ergonomic_matches.into_iter().next());
                if let Some(symbol) = matched_symbol {
                    // No alias needed when the binding already IS the
                    // symbol (raw exact-match, unaliased).
                    if symbol != local_name {
                        import_function_ffi_aliases.insert(local_name.clone(), symbol);
                    }
                    continue;
                }
            }

            // Issue #5916: the `NamespaceReExport` we are about to scan
            // for may not sit in the module we import from — it can be
            // one or more `export { X } from "src"` hops upstream. A
            // barrel that does
            //     export { Token } from "./selfns"   // ReExport
            // where `selfns.ts` declares
            //     export * as Token from "./selfns"  // NamespaceReExport
            // exposes `Token` as a NAMESPACE, but the scan below only
            // looked at the barrel's own exports, saw a plain `ReExport`,
            // and fell through to the ordinary value path. `Token.estimate(…)`
            // then lowered to a `StaticMethodCall` referencing
            // `__perry_wrap_perry_fn_<barrel>__Token` — a closure wrapper
            // no module emits, so the link failed outright. (A ReExport of
            // an ordinary function/const across the same hop links fine;
            // it is specifically a NAMESPACE-valued binding that needs the
            // namespace routing.)
            //
            // Walk the re-export chain first so the scan runs against the
            // module that actually DECLARES the namespace, under the name
            // it declares it with. When no hop applies (the overwhelmingly
            // common case) this leaves the scan target exactly where it was,
            // so behaviour is unchanged.
            let mut ns_scan_hir = source_module;
            let mut ns_scan_path = resolved_path_str.clone();
            let mut ns_scan_name = exported_name.clone();
            for _ in 0..MAX_REEXPORT_HOPS {
                let Some(hir) = ns_scan_hir else { break };
                // Already the declaring module — nothing to follow.
                if hir.exports.iter().any(|e| {
                    matches!(
                        e,
                        perry_hir::Export::NamespaceReExport { name, .. }
                            if *name == ns_scan_name
                    )
                }) {
                    break;
                }
                // Follow either an explicit named re-export or an
                // `export *` barrel whose target owns this name. The
                // latter is how Effect and OpenCode expose namespace
                // values through public entry points.
                let named_hop = hir.exports.iter().find_map(|e| match e {
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } if *exported == ns_scan_name => Some((source.clone(), imported.clone())),
                    _ => None,
                });
                let export_all_hop = || {
                    hir.exports.iter().find_map(|e| {
                        let perry_hir::Export::ExportAll { source } = e else {
                            return None;
                        };
                        let (target_path, _) = resolve_import_with_context(
                            source,
                            std::path::Path::new(&ns_scan_path),
                            &ctx,
                        )?;
                        let target = target_path.to_string_lossy().to_string();
                        all_module_exports
                            .get(&target)
                            .is_some_and(|exports| exports.contains_key(&ns_scan_name))
                            .then(|| (source.clone(), ns_scan_name.clone()))
                    })
                };
                // `import { X } from "m"; export { X }` re-exports X
                // exactly as `export { X } from "m"` does, but lowers to
                // an Import plus `Export::Named`, which neither arm above
                // matches — so the scan stopped one module short of a
                // `NamespaceReExport` origin and the local was never
                // classified as a namespace.
                let named_import_hop = || {
                    let local = hir.exports.iter().find_map(|e| match e {
                        perry_hir::Export::Named { local, exported }
                            if *exported == ns_scan_name =>
                        {
                            Some(local.as_str())
                        }
                        _ => None,
                    })?;
                    hir.imports.iter().find_map(|import| {
                        if import.type_only || import.runtime_erased {
                            return None;
                        }
                        import.specifiers.iter().find_map(|spec| match spec {
                            perry_hir::ImportSpecifier::Named {
                                imported,
                                local: import_local,
                            } if import_local == local => {
                                Some((import.source.clone(), imported.clone()))
                            }
                            _ => None,
                        })
                    })
                };
                let Some((hop_src, hop_imported)) =
                    named_hop.or_else(export_all_hop).or_else(named_import_hop)
                else {
                    break;
                };
                let Some((hop_path, _)) = resolve_import_with_context(
                    &hop_src,
                    std::path::Path::new(&ns_scan_path),
                    &ctx,
                ) else {
                    break;
                };
                let Some(hop_hir) = ctx.native_modules.get(&hop_path) else {
                    break;
                };
                ns_scan_path = hop_path.to_string_lossy().to_string();
                ns_scan_hir = Some(hop_hir);
                ns_scan_name = hop_imported;
            }

            // Issue #310: when the source module re-exports the
            // imported name as a namespace (`export * as Foo from
            // "./Foo"`), the local binding behaves identically to
            // `import * as Foo from "pkg/Foo"` — `Foo.member` should
            // dispatch through the namespace path. Detect this by
            // looking at the source module's HIR exports for a
            // `NamespaceReExport` whose name matches the imported
            // name, then route the local through `namespace_imports`
            // + register the namespace target's full export surface.
            // Keep phase on named aliases through Named/ReExport/ExportAll barrels.
            if let Some(target) = deferred_namespace_export_targets
                .get(&(resolved_path_str.clone(), exported_name.clone()))
            {
                namespace_imports.push(local_name.clone());
                deferred_namespace_imports.insert(local_name.clone());
                namespace_source_prefixes.insert(
                    local_name.clone(),
                    compute_module_prefix(
                        &target.to_string_lossy(),
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    ),
                );
                continue;
            }
            let mut handled_as_namespace_reexport = false;
            if let Some(src_hir) = ns_scan_hir {
                for export in &src_hir.exports {
                    if let perry_hir::Export::NamespaceReExport {
                        source: ns_src,
                        name,
                    } = export
                    {
                        if name != &ns_scan_name {
                            continue;
                        }
                        // Native namespace targets (for example
                        // `export * as NodeWS from "ws"`) have no HIR
                        // module and no `@__perry_ns_ws` global. The
                        // declaring module emits a zero-arg namespace
                        // getter; classify this named import as a var so
                        // consumer code calls that getter.
                        if perry_hir::is_native_module_specifier(ns_src) {
                            let declaring_prefix = compute_module_prefix(
                                &ns_scan_path,
                                &ctx.project_root,
                                &ctx.module_prefix_overrides,
                            );
                            import_function_prefixes.insert(local_name.clone(), declaring_prefix);
                            if local_name != ns_scan_name {
                                import_function_origin_names
                                    .insert(local_name.clone(), ns_scan_name.clone());
                            }
                            imported_vars.insert(local_name.clone());
                            handled_as_namespace_reexport = true;
                            break;
                        }
                        let importer = std::path::Path::new(&ns_scan_path);
                        let Some((ns_target, _)) =
                            resolve_import_with_context(ns_src, importer, &ctx)
                        else {
                            break;
                        };
                        let ns_target_str = ns_target.to_string_lossy().to_string();
                        let Some(target_exports) = all_module_exports.get(&ns_target_str) else {
                            break;
                        };
                        namespace_imports.push(local_name.clone());
                        for (export_name, origin_path) in target_exports {
                            if perry_hir::is_cjs_record_export(export_name) {
                                continue;
                            }
                            let origin_prefix = compute_module_prefix(
                                origin_path,
                                &ctx.project_root,
                                &ctx.module_prefix_overrides,
                            );
                            // #10945: a namespace member enters the FLAT maps below only as a
                            // best-effort fallback for a bare-name call (#5927). A bare name that is a
                            // global intrinsic (`Array`, `Map`, `Request`, ...) never means the member in
                            // an importer that did not import it by name, and an entry here makes the
                            // importer's `new Array(n)` construct the member instead (`lower_new`'s
                            // `user_owns_construction`) -- effect's `Array.ts` exports
                            // `const Array = globalThis.Array`. Same rule #10356 applies to implicitly
                            // registered classes. The per-namespace entries are kept, so `ns.Array`
                            // still resolves.
                            let flat =
                                !perry_hir::analysis::is_global_intrinsic_value_name(export_name)
                                    && !bound_import_locals.contains(export_name.as_str());
                            // Issue #5927: `or_insert` — see the
                            // matching rationale on the
                            // `namespace_like_local` branch above.
                            // A namespace member is a best-effort
                            // fallback in this flat map; a PLAIN
                            // named import of the same bare name
                            // has no other resolution path and
                            // must always win, regardless of
                            // import-statement order.
                            if flat {
                                import_function_prefixes
                                    .entry(export_name.clone())
                                    .or_insert_with(|| origin_prefix.clone());
                            }
                            // Issue #5922 (companion to #680): also
                            // register under the per-namespace key so
                            // `Context.foo` and `Option.foo` resolve to
                            // their own sources even when two
                            // namespace-reexport targets imported into
                            // the same file happen to export a member
                            // with the same bare name. Without this,
                            // codegen's `expr/static_method.rs` (plus
                            // `namespace_call.rs` / `property_get.rs`
                            // for lowercase-receiver call/read forms)
                            // fall through to the flat
                            // `import_function_prefixes`, which the
                            // last-registered namespace silently wins.
                            namespace_member_prefixes.insert(
                                (local_name.clone(), export_name.clone()),
                                origin_prefix.clone(),
                            );
                            // Issue #678: surface origin-name overrides
                            // for the NamespaceReExport branch too.
                            let resolved_origin_name = all_module_export_origin_names
                                .get(&ns_target_str)
                                .and_then(|m| m.get(export_name))
                                .cloned();
                            if let Some(ref origin_name) = resolved_origin_name {
                                if flat && origin_name != export_name {
                                    // Issue #5927: `or_insert` — see
                                    // the matching rationale above.
                                    import_function_origin_names
                                        .entry(export_name.clone())
                                        .or_insert_with(|| origin_name.clone());
                                }
                            }
                            // Issue #5924: unconditionally register
                            // every member under the per-namespace
                            // key, mirroring `namespace_member_prefixes`
                            // above (populated for every export, not
                            // just renamed ones). Found via a
                            // real-world `sst/opencode` compile:
                            // `import { Effect, Layer, Context,
                            // Schema, Types } from "effect"`
                            // processes all five namespace-reexport
                            // targets into this file's shared maps.
                            // When an EARLIER-processed namespace
                            // (e.g. `Effect`) re-exports a member
                            // under a rename (e.g. `Service`), the
                            // flat `import_function_origin_names`
                            // entry it leaves behind clobbers a
                            // LATER-processed namespace's (e.g.
                            // `Context`'s) *unrenamed* member of the
                            // same name — `Context.Service` resolved
                            // to the wrong symbol suffix and linking
                            // failed with an undefined
                            // `perry_fn_..._Context_ts__<
                            // wrong-suffix>` symbol. A *sparse*
                            // per-namespace map (only renamed
                            // members) doesn't fully fix this: an
                            // unrenamed member with no entry here
                            // would still fall back to the
                            // (possibly contaminated) flat map, so
                            // every member gets an entry — the
                            // resolved origin name when renamed,
                            // else the export name itself.
                            namespace_member_origin_names.insert(
                                (local_name.clone(), export_name.clone()),
                                resolved_origin_name
                                    .clone()
                                    .unwrap_or_else(|| export_name.clone()),
                            );

                            let key = (origin_path.clone(), export_name.clone());
                            let scoped_func_key =
                                perry_codegen::namespace_member_func_key(&local_name, export_name);
                            if let Some(&param_count) = exported_func_param_counts.get(&key) {
                                if flat {
                                    imported_param_counts.insert(export_name.clone(), param_count);
                                }
                                imported_param_counts.insert(scoped_func_key.clone(), param_count);
                            }
                            if exported_func_has_rest.get(&key).copied().unwrap_or(false) {
                                if flat {
                                    imported_has_rest.insert(export_name.clone());
                                }
                                imported_has_rest.insert(scoped_func_key.clone());
                            }
                            if exported_func_synthetic_arguments.contains(&key) {
                                if flat {
                                    imported_synthetic_arguments.insert(export_name.clone());
                                }
                                imported_synthetic_arguments.insert(scoped_func_key);
                            }
                            // Issue #321: NamespaceReExport members
                            // that are var-shaped exports (the
                            // canonical `export const succeed = (v) =>
                            // ...` shape in effect/Effect.ts and
                            // co-equivalent re-export hubs) must land
                            // in `imported_vars` under a namespace-
                            // qualified key so the codegen's
                            // StaticMethodCall and namespace-member
                            // call sites route through the zero-arg
                            // getter + `js_closure_callN`. Without
                            // this, `import { Effect } from "effect";
                            // Effect.succeed(42)` emitted a 1-arg
                            // direct call against the 0-arg getter
                            // — the source returned the closure
                            // pointer unchanged and `typeof
                            // Effect.succeed(42)` was `"function"`,
                            // and `runSync(program)` then threw
                            // `Cannot read properties of undefined`
                            // on `program._tag`. Mirrors the
                            // `Namespace { local }` branch above.
                            let origin_key_under_origin_name = resolved_origin_name
                                .as_ref()
                                .map(|name| (origin_path.clone(), name.clone()));
                            if exported_var_names.contains(&key)
                                || origin_key_under_origin_name
                                    .as_ref()
                                    .map(|key| exported_var_names.contains(key))
                                    .unwrap_or(false)
                            {
                                imported_vars.insert(perry_codegen::namespace_member_var_key(
                                    &local_name,
                                    export_name,
                                ));
                            }
                            // #9285: a renamed class re-export is
                            // indexed under its origin name, while this
                            // namespace exposes `export_name`. Resolve
                            // through the same origin key used for the
                            // var classification above so the scoped
                            // ImportedClass retains both identities.
                            let imported_class = exported_classes.get(&key).or_else(|| {
                                origin_key_under_origin_name
                                    .as_ref()
                                    .and_then(|origin_key| exported_classes.get(origin_key))
                            });
                            if let Some(class) = imported_class {
                                let class_prefix = canonical_class_source_prefix(
                                    class,
                                    &class_canonical_path,
                                    &ctx.project_root,
                                    &ctx.module_prefix_overrides,
                                    &origin_prefix,
                                );
                                let local_alias = if export_name == &class.name {
                                    None
                                } else {
                                    Some(export_name.clone())
                                };
                                let mut imported_class = imported_class_from_hir(
                                    class,
                                    class_prefix,
                                    local_alias,
                                    proven_this_methods_for_import(
                                        class,
                                        &class_proven_this_methods,
                                    ),
                                    proven_this_methods_for_import(
                                        class,
                                        &class_proven_this_tower_methods,
                                    ),
                                );
                                imported_class.namespace = Some(local_name.clone());
                                imported_classes.push(imported_class);
                            }
                        }
                        // A named namespace re-export can itself expose
                        // nested namespace aliases (Zod's `z.core`,
                        // `z.locales`, `z.iso`, and `z.coerce` shape).
                        // Mark those members explicitly and overwrite
                        // the declaring-barrel prefixes registered by
                        // the ordinary export walk above with the
                        // namespace TARGET prefixes.
                        if let Some(nested) = namespace_reexport_targets.get(&ns_target_str) {
                            for (alias, target_path) in nested {
                                let target_prefix = compute_module_prefix(
                                    &target_path.to_string_lossy(),
                                    &ctx.project_root,
                                    &ctx.module_prefix_overrides,
                                );
                                namespace_member_prefixes
                                    .insert((local_name.clone(), alias.clone()), target_prefix);
                                namespace_member_nested.insert((local_name.clone(), alias.clone()));
                            }
                        }
                        handled_as_namespace_reexport = true;
                        break;
                    }
                }
            }
            if handled_as_namespace_reexport {
                continue;
            }

            let key = (resolved_path_str.clone(), exported_name.clone());

            // Resolve the ORIGIN path of `exported_name` by following
            // re-exports. `index.js`'s `export { pgTable } from "./table.js"`
            // means the immediate import resolves to index.js but the
            // actual `Let pgTable = (...) => ...` lives in table.js. The
            // `exported_var_names` set is keyed by the ORIGIN path, so
            // looking up `(index.js, "pgTable")` misses; we need to walk
            // the re-export chain to find table.js. Refs #420.
            let origin_path: String =
                if let Some(exports) = all_module_exports.get(&resolved_path_str) {
                    if let Some(p) = exports.get(&exported_name) {
                        p.clone()
                    } else {
                        resolved_path_str.clone()
                    }
                } else {
                    resolved_path_str.clone()
                };
            let origin_key = (origin_path.clone(), exported_name.clone());

            // Resolve effective prefix (follow re-exports)
            let effective_prefix = if origin_path != resolved_path_str {
                compute_module_prefix(
                    &origin_path,
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                )
            } else {
                source_prefix.clone()
            };

            // Issue #<TBD>: only key by `exported_name` in the
            // no-rename case (`local_name == exported_name`), where
            // the HIR's `ExternFuncRef` genuinely carries that
            // string. In the aliased case (#35/#321 above:
            // `ExternFuncRef` carries the LOCAL name, unique per
            // import site), inserting under `exported_name` too is
            // not just redundant — `exported_name` is whatever the
            // ORIGIN module happens to call it, so it can collide
            // with an unrelated LOCAL alias elsewhere in the same
            // file. Concrete repro: `import { a as n, c as a } from
            // "./x"; import { a as t } from "./y"` — the second
            // specifier's exported name "a" overwrote the first
            // import's *local* alias "a" (from `c as a`), silently
            // repointing `ExternFuncRef { name: "a" }` at module y
            // instead of x. Only inserting the ALIASED case under
            // `local_name` (never also under `exported_name`) keeps
            // every key in this map unique per file — local names
            // can't collide with each other (each `let`/import
            // binding needs a distinct identifier), but exported
            // names from different source modules can and do.
            if local_name == exported_name {
                import_function_prefixes.insert(exported_name.clone(), effective_prefix.clone());
            } else {
                import_function_prefixes.insert(local_name.clone(), effective_prefix.clone());
            }

            // Issue #678: if the import chain renames through a
            // re-export (`export { default as render } from
            // './render.js'`), the symbol in the origin module
            // is `perry_fn_<origin>__default`, not
            // `perry_fn_<origin>__render`. Surface the deeper
            // origin name via `import_function_origin_names` so
            // the codegen can pick the right suffix when forming
            // the extern symbol. The map is sparse — entries are
            // only inserted when origin_name != exported_name.
            let resolved_origin_name = all_module_export_origin_names
                .get(&resolved_path_str)
                .and_then(|m| m.get(&exported_name))
                .cloned();
            if let Some(ref origin_name) = resolved_origin_name {
                if origin_name != &exported_name {
                    // Key by the same rule as `import_function_prefixes`
                    // above: the LOCAL name for an aliased import, the
                    // exported name otherwise — the HIR's `ExternFuncRef`
                    // carries exactly that string. Also inserting an
                    // aliased import under its EXPORTED name poisons any
                    // same-file binding that happens to share it:
                    // `import { XML } from "a"` + `import { XML as C }
                    // from "b"` (where b's barrel does `export { default
                    // as XML }`) rewrote a's `XML` suffix to `default`
                    // and the link failed on `perry_fn_<a>__default`
                    // (the fast-xml-parser × is-unsafe graph).
                    if local_name == exported_name {
                        import_function_origin_names
                            .insert(exported_name.clone(), origin_name.clone());
                    } else {
                        import_function_origin_names
                            .insert(local_name.clone(), origin_name.clone());
                    }
                }
            }

            // Issue #35 (#321): companion to the HIR-side change in
            // `module_decl.rs` (Named specifier now registers
            // `(local, local)`, so an ALIASED named import's
            // `ExternFuncRef` carries the unique LOCAL name). The
            // origin module still emits its symbol under the EXPORTED
            // name, so map `local → exported_name` (or the deeper
            // re-export origin name when one applies) here so codegen
            // forms `perry_fn_<src>__<exported>` rather than
            // `perry_fn_<src>__<local>`. Mirrors the #901 Default-import
            // override below. Only needed when `local != exported`
            // (the alias case); the no-alias case carries the export
            // name verbatim. Skip if the re-export-rename block above
            // already inserted a (deeper) override for this local.
            if matches!(spec, perry_hir::ImportSpecifier::Named { .. })
                && local_name != exported_name
                && !import_function_origin_names.contains_key(&local_name)
            {
                import_function_origin_names.insert(local_name.clone(), exported_name.clone());
            }

            // Issue #901: companion to the HIR-side change at
            // `crates/perry-hir/src/lower.rs`'s Default specifier
            // (which now registers `(local, local)` instead of
            // `(local, "default")`). The HIR's `ExternFuncRef` now
            // carries the LOCAL name (unique per import site), so
            // `import_function_prefixes.get(local)` resolves to the
            // right source module. But the symbol the codegen emits
            // must still be `perry_fn_<src>__default` (or whatever
            // origin-name the source actually exports default as),
            // not `perry_fn_<src>__<local>` — the source module emits
            // its default-export symbol under the literal "default"
            // suffix. Insert the local→"default" override (or the
            // resolved origin name, when a re-export renamed it) so
            // every `perry_fn_<src>__<suffix>` construction site
            // probing `import_function_origin_names` picks the right
            // suffix. Pre-fix two same-file default imports of
            // different modules collided on the "default" key and
            // pino's `SORTING_ORDER.ASC` threw because `_req_9`
            // (`./lib/constants`) and `_req_10` (`./lib/tools`) both
            // resolved to `./lib/tools`. Pairs with the HIR change;
            // both must land for the resolution to be correct.
            if matches!(spec, perry_hir::ImportSpecifier::Default { .. }) {
                let suffix = resolved_origin_name
                    .clone()
                    .unwrap_or_else(|| exported_name.clone());
                import_function_origin_names.insert(local_name.clone(), suffix);
            }

            // Imported variables (not functions) — ExternFuncRef-as-value
            // should call the getter, not wrap as closure. Look up by the
            // ORIGIN path (where the `Let X = ...` actually lives), not
            // the immediate import path. Without this, re-exports through
            // `index.js` barrel files (drizzle's `pg-core/index.js`,
            // hono's adapter index files, etc.) silently fall through to
            // the direct-call path which treats the zero-arg getter's
            // return value AS the call result — pgTable("users", cols)
            // returned the closure handle (typeof === "function") with no
            // pgTable body actually invoked.
            //
            // Issue #678 followup: when a re-export rename routes
            // the import through `export default <var>`, the origin
            // module's `exported_objects` carries the synthetic
            // "default" entry (the only thing exported at that
            // shape) — not the consumer-visible name. Probe both
            // keys so the var-vs-function classification fires
            // even when re-export renaming is in play.
            let origin_key_under_origin_name = resolved_origin_name
                .as_ref()
                .map(|n| (origin_path.clone(), n.clone()));
            let source_exports_object =
                exported_var_names.contains(&(resolved_path_str.clone(), exported_name.clone()));
            if source_exports_object
                || exported_var_names.contains(&origin_key)
                || origin_key_under_origin_name
                    .as_ref()
                    .map(|k| exported_var_names.contains(k))
                    .unwrap_or(false)
            {
                // #10286: key this set by the LOCAL name only, exactly as
                // `import_function_prefixes` above already does. Codegen
                // asks `ctx.imported_vars.contains(name)` with the name an
                // `ExternFuncRef` carries, and in the aliased case that is
                // the LOCAL name. Inserting the ORIGIN module's
                // `exported_name` too claims an identifier this module may
                // bind to something else entirely: minifiers reuse short
                // aliases across import statements, so
                // `import { t as e } from "./a"; import { extend as t } from "./b"`
                // put "t" in this set on behalf of module a, which made the
                // call `t(...)` compile as a var read of a not-yet-published
                // slot instead of a call to b's function — undefined during
                // module init, correct afterwards. Local names cannot
                // collide with each other inside one module (each binding
                // needs a distinct identifier), but exported names from
                // different source modules can and do.
                if local_name == exported_name {
                    imported_vars.insert(exported_name.clone());
                } else {
                    imported_vars.insert(local_name.clone());
                }

                let origin_export_name = resolved_origin_name
                    .clone()
                    .unwrap_or_else(|| exported_name.clone());
                if let Some(capability) =
                    exported_object_literals.get(&(origin_path.clone(), origin_export_name.clone()))
                {
                    imported_classes.push(imported_object_literal_from_capability(
                        capability,
                        effective_prefix.clone(),
                        origin_export_name,
                        local_name.clone(),
                    ));
                }
            }

            // Imported classes
            if let Some(class) = exported_classes.get(&key) {
                let class_prefix = canonical_class_source_prefix(
                    class,
                    &class_canonical_path,
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                    &effective_prefix,
                );
                // Issue #665: when the user wrote `import X from "pkg"`
                // and `pkg`'s default export is a class, the importer
                // still registers `exported_name="default"` into
                // `import_function_prefixes` above. Codegen's wrapper-
                // emission loop iterates that map and — for any name
                // NOT in `imported_class_names` — emits a function
                // wrapper that calls `perry_fn_<src>__default`, which
                // the source module never defines (the source only has
                // a `_Child_constructor` symbol). That declares an
                // unresolved extern and the link step errors with
                // `Undefined symbols: ___perry_wrap_perry_fn_<src>__default`.
                // Push a SECOND ImportedClass entry whose `local_alias`
                // is the exported_name (`"default"` for default imports,
                // or the original-name for `{ Foo as Bar }`-style
                // renames). codegen's `imported_class_names` builder
                // adds both `ic.name` and `ic.local_alias`, so the
                // exported_name lands in the set and the wrapper-
                // emission loop takes the `is_class` no-op-stub branch
                // instead of declaring a phantom function. The second
                // entry also registers `class_ids[exported_name]`,
                // letting consumer-side `Expr::ExternFuncRef { name:
                // exported_name }` resolve to the class-id NaN-box.
                if local_name != exported_name {
                    imported_classes.push(imported_class_from_hir(
                        class,
                        class_prefix.clone(),
                        Some(exported_name.clone()),
                        proven_this_methods_for_import(class, &class_proven_this_methods),
                        proven_this_methods_for_import(class, &class_proven_this_tower_methods),
                    ));
                }
                imported_classes.push(imported_class_from_hir(
                    class,
                    class_prefix,
                    if local_name != class.name {
                        Some(local_name.clone())
                    } else {
                        None
                    },
                    proven_this_methods_for_import(class, &class_proven_this_methods),
                    proven_this_methods_for_import(class, &class_proven_this_tower_methods),
                ));
            }

            // Imported param counts
            if let Some(&param_count) = exported_func_param_counts.get(&key) {
                imported_param_counts.insert(exported_name.clone(), param_count);
                if local_name != exported_name {
                    imported_param_counts.insert(local_name.clone(), param_count);
                }
            }

            // Issue #608 — propagate has_rest alongside the param
            // count so the cross-module call site can pack the
            // trailing args into a rest array.
            if exported_func_has_rest.get(&key).copied().unwrap_or(false) {
                imported_has_rest.insert(exported_name.clone());
                if local_name != exported_name {
                    imported_has_rest.insert(local_name.clone());
                }
            }
            if exported_func_synthetic_arguments.contains(&key) {
                imported_synthetic_arguments.insert(exported_name.clone());
                if local_name != exported_name {
                    imported_synthetic_arguments.insert(local_name.clone());
                }
            }

            // Imported return types
            if let Some(return_type) = exported_func_return_types.get(&key) {
                imported_return_types.insert(local_name.clone(), return_type.clone());
            }

            // #7170 R2: cross-module return-shape provenance. Resolve
            // the same exact origin path/name the call-symbol plumbing
            // above uses, then install both halves atomically:
            //
            //  * LOCAL ExternFuncRef name -> returned shape, and
            //  * the source class's field metadata in imported_classes.
            //
            // The producer pre-pass exports anonymous record shapes
            // only. Their names content-address the complete field
            // shape, so a same-named local class is the same layout;
            // named user classes remain fail-closed in this increment.
            let return_shape_origin_name = resolved_origin_name
                .as_ref()
                .unwrap_or(&exported_name)
                .clone();
            let return_shape_key = (origin_path.clone(), return_shape_origin_name);
            if let Some(class) = exported_return_shapes.get(&return_shape_key).copied() {
                let imported_index = match imported_classes
                    .iter()
                    .position(|imported| imported.name == class.name)
                {
                    Some(index) => index,
                    None => {
                        let class_prefix = compute_module_prefix(
                            &origin_path,
                            &ctx.project_root,
                            &ctx.module_prefix_overrides,
                        );
                        imported_classes.push(imported_class_from_hir(
                            class,
                            class_prefix,
                            None,
                            proven_this_methods_for_import(class, &class_proven_this_methods),
                            proven_this_methods_for_import(class, &class_proven_this_tower_methods),
                        ));
                        imported_classes.len() - 1
                    }
                };
                let imported = &mut imported_classes[imported_index];
                if !imported.return_shape_imports.contains(&local_name) {
                    imported.return_shape_imports.push(local_name.clone());
                }
            }

            // Imported async functions
            if exported_async_funcs.contains(&key) {
                imported_async_set.insert(local_name.clone());
                if local_name != exported_name {
                    imported_async_set.insert(exported_name.clone());
                }
            }

            // Imported enums
            if let Some(members) = exported_enums.get(&key) {
                imported_enums.push((local_name.clone(), members.clone()));
            }
        }

        // Named imports only bring in explicitly-imported symbols, so
        // a class that leaks out of the source module as the return
        // type of an imported *function* (e.g. `import { makeThing }`
        // where `makeThing(): Promise<Thing>`) leaves `Thing` invisible
        // to this module's dispatch tables. `t.doWork(...)` then can't
        // find `("Thing", "doWork")` in `ctx.methods` and falls through
        // to `js_native_call_method`, which returns the receiver's
        // ObjectHeader as a stub. Closes #83.
        //
        // Mirror the namespace-import behavior: for every
        // native-compiled module we import from (and every module that
        // module transitively re-exports from), enumerate every class
        // defined in that module and register it for dispatch, even
        // when the class name wasn't in the specifier list. Local
        // classes with the same name take precedence in
        // `compile_module` (the `class_table.contains_key` check), so
        // this doesn't clobber anything.
        //
        // We iterate `ctx.native_modules` directly — NOT the
        // `exported_classes` BTreeMap. `exported_classes` gets alias
        // entries stamped under every re-exporter's path (the
        // `Export::ReExport` / `Export::ExportAll` propagation loop
        // above), so iterating it would hand us the class keyed by
        // `index.ts` when it was actually compiled under
        // `pool.ts`. Using each module's own `hir.classes` Vec guarantees
        // `src_path` is the TRUE defining module, so the mangled
        // `perry_method_<source_prefix>__<Class>__<method>` symbol
        // matches what that module actually emitted (otherwise the
        // linker fails with "undefined symbol
        // _perry_method_src_index_ts__Pool__query" when Pool was
        // compiled under src_pool_ts).
        let mut origin_paths: std::collections::HashSet<String> = std::collections::HashSet::new();
        origin_paths.insert(resolved_path_str.clone());
        if let Some(exports) = all_module_exports.get(&resolved_path_str) {
            for origin_path in exports.values() {
                origin_paths.insert(origin_path.clone());
            }
        }
        for (src_pathbuf, src_hir) in &ctx.native_modules {
            let src_path = src_pathbuf.to_string_lossy().to_string();
            if !origin_paths.contains(&src_path) {
                continue;
            }
            for class in &src_hir.classes {
                if !class.is_exported {
                    continue;
                }
                // #10356: this loop registers classes the importing module
                // never named in its specifier list. The comment above
                // argues that is safe because a same-named LOCAL class
                // wins in `compile_module` — true, but a global intrinsic
                // is not a local class, so nothing outranks the implicit
                // entry and `new Request(...)` in the importer builds the
                // exporter's `class Request` instead of the global one.
                // (A generated SDK exporting `Request`/`Response`/`Headers`
                // is common: hey-api, openapi-typescript, oazapfts.)
                // An EXPLICIT `import { Request } from "./mod.js"` is
                // pushed by the specifier-driven sites above and already
                // wins the name dedup below, so it is unaffected.
                if perry_hir::analysis::is_global_intrinsic_value_name(&class.name)
                    || specifier_bound_names.contains(&class.name)
                {
                    continue;
                }
                // Dedup across multiple import statements: the same class
                // may be transitively reachable from several imports, and
                // the same-class-twice case would produce duplicate
                // `@perry_class_keys_<modprefix>__<Class>` globals in IR.
                // Same-name local classes win via `compile_module`'s
                // class_table check, so this filter is strictly about
                // cross-module twinning.
                if imported_classes.iter().any(|c| c.name == class.name) {
                    continue;
                }
                let class_prefix = compute_module_prefix(
                    &src_path,
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                );
                imported_classes.push(imported_class_from_hir(
                    class,
                    class_prefix,
                    None,
                    proven_this_methods_for_import(class, &class_proven_this_methods),
                    proven_this_methods_for_import(class, &class_proven_this_tower_methods),
                ));
            }
        }
    }

    // Issue #678 followup: V8-fallback imports. Native imports above
    // wire `perry_fn_<src>__<name>` extern symbols; V8 imports route
    // through the runtime bridge instead. We populate BOTH
    // `import_function_prefixes` (with a synthetic prefix so the
    // codegen's `Some(source_prefix) = prefixes.get(name)` arm fires
    // and the V8-specifier short-circuit inside it triggers) AND
    // `import_function_v8_specifiers` (the actual specifier the bridge
    // hands to `js_load_module`). The synthetic prefix never reaches
    // a `perry_fn_...` symbol because every codegen site probes
    // `import_function_v8_specifiers` first.
    for import in &hir_module.imports {
        if import.type_only || import.runtime_erased {
            continue;
        }
        if import.module_kind != perry_hir::ModuleKind::Interpreted {
            continue;
        }
        // The V8 bridge takes a specifier string and resolves it
        // through deno_core's Node loader — bare specifiers like
        // "ink" and absolute paths both work. Prefer the resolved
        // canonical path (matches the `JsModule.specifier` key in
        // `ctx.js_modules`) so the same module-handle cache hits
        // across imports of the same package from different sites.
        let specifier = import
            .resolved_path
            .clone()
            .unwrap_or_else(|| import.source.clone());
        let synthetic_prefix = format!("__v8__{}", sanitize_name(&specifier));
        for spec in &import.specifiers {
            match spec {
                perry_hir::ImportSpecifier::Named { imported, local } => {
                    import_function_prefixes.insert(local.clone(), synthetic_prefix.clone());
                    import_function_v8_specifiers.insert(local.clone(), specifier.clone());
                    if local != imported {
                        import_function_prefixes.insert(imported.clone(), synthetic_prefix.clone());
                        import_function_v8_specifiers.insert(imported.clone(), specifier.clone());
                        // Issue #818 (Effect.succeed pattern) follow-up:
                        // when an aliased named-import (`import { Foo
                        // as Bar }`) of a V8 module is used as a
                        // static-method receiver (`Bar.method(...)`),
                        // the codegen's StaticMethodCall arm sees
                        // class_name = "Bar" — but the V8 namespace
                        // exposes the property under "Foo". Record the
                        // local→imported mapping in
                        // `import_function_origin_names` so the bridge
                        // call reaches the right namespace property.
                        // Without this, aliased Effect-shaped imports
                        // would look up a missing property and fall to
                        // undefined.
                        import_function_origin_names.insert(local.clone(), imported.clone());
                    }
                }
                perry_hir::ImportSpecifier::Default { local } => {
                    import_function_prefixes.insert(local.clone(), synthetic_prefix.clone());
                    import_function_v8_specifiers.insert(local.clone(), specifier.clone());
                    // #1195 — `import YAML from "yaml"` lands here.
                    // When the local name is used as a static-method
                    // receiver (`YAML.parse(...)`), the StaticMethodCall
                    // arm in expr/static_method.rs looks up
                    // `import_function_origin_names[class_name]` to
                    // pick the namespace property name, falling back
                    // to the local name. Without this insert, the
                    // bridge would ask V8 for `ns.YAML` (which doesn't
                    // exist on the proxy module's namespace; it
                    // re-exports the default under the literal
                    // "default" key). Record the local→"default"
                    // override so the bridge resolves the right
                    // namespace property.
                    import_function_origin_names.insert(local.clone(), "default".to_string());
                }
                perry_hir::ImportSpecifier::Namespace { local } => {
                    // Namespace bindings (`import * as X from "ink"`)
                    // are already registered into `namespace_imports`
                    // by the pre-loop above. For pure-namespace usage
                    // with no companion `Named` import, the V8 module
                    // has no static export list to register members
                    // against — so we record `local → specifier` here.
                    // The codegen's StaticMethodCall arm and the
                    // namespace-member-call arm in `lower_call.rs`
                    // probe `namespace_v8_specifiers` and, on a hit,
                    // emit `js_call_v8_export(specifier, member,
                    // args, argc)` so `R.sum([1,2,3])` (`import * as
                    // R from "ramda"`) reaches V8 instead of falling
                    // to the `double_literal(0.0)` stub. Unblocks
                    // ramda / date-fns / jose / effect wildcard
                    // namespace usage.
                    namespace_v8_specifiers.insert(local.clone(), specifier.clone());
                }
            }
        }
    }

    // Issue #841: register named + namespace imports from the
    // five recognized Node submodules — `node:timers/promises`,
    // `node:readline/promises`, `node:stream/promises`,
    // `node:stream/consumers`, `node:sys`. These don't resolve
    // to anything perry-stdlib can back, but the runtime ships
    // a `js_node_submodule_export_as_function` helper that
    // returns a function singleton for each known export, plus
    // `js_node_submodule_namespace` for namespace shapes.
    //
    // Without this registration the codegen's `ExternFuncRef`
    // value-form catch-all fell to TAG_TRUE, so `typeof
    // setTimeout` (from `node:timers/promises`) reported
    // `"boolean"` instead of `"function"`. Namespaces were
    // hard-errored at module-collection time pre-fix
    // (`collect_modules.rs::known_node_submodule_key`); they
    // now flow through and land here.
    for import in &hir_module.imports {
        if import.type_only || import.runtime_erased {
            continue;
        }
        let submod_key = match self::collect_modules::known_node_submodule_key(&import.source) {
            Some(k) => k.to_string(),
            None => continue,
        };
        for spec in &import.specifiers {
            match spec {
                perry_hir::ImportSpecifier::Named { imported, local } => {
                    // #1213: node:timers named imports (`import {
                    // setTimeout } from "node:timers"`) keep the global
                    // timer codegen fast-path (which handles the
                    // `setTimeout(fn, delay, ...args)` varargs form).
                    // Routing them through the submodule thunk here
                    // would drop varargs — only the `import * as`
                    // namespace shape uses the submodule.
                    if submod_key != "timers" {
                        // Register ONLY the local binding. For an
                        // aliased import (`import { setTimeout as ac5 }
                        // from "node:timers/promises"`) the in-scope
                        // name is `ac5`; the imported name `setTimeout`
                        // is NOT bound here — it still refers to the
                        // GLOBAL `setTimeout(callback, delay)`. A prior
                        // version also keyed the map by `imported` when
                        // `local != imported`, which made the bare
                        // global `setTimeout(fn, ms)` divert to the
                        // delay-first promises thunk and reject with
                        // `The "delay" argument must be of type number.
                        // Received function`. Keying only by `local`
                        // keeps the alias routed to the submodule export
                        // and leaves the unshadowed global intact.
                        import_function_node_submodule
                            .insert(local.clone(), (submod_key.clone(), imported.clone()));
                    }
                }
                perry_hir::ImportSpecifier::Default { local } => {
                    // Default imports route to "default" — known Node
                    // submodules expose an object-valued default export
                    // that is distinct from the namespace object.
                    import_function_node_submodule
                        .insert(local.clone(), (submod_key.clone(), "default".to_string()));
                }
                perry_hir::ImportSpecifier::Namespace { local } => {
                    namespace_node_submodules.insert(local.clone(), submod_key.clone());
                    // Already in `namespace_imports` via the
                    // pre-loop at L3441; nothing else to do.
                }
            }
        }
    }

    // Do not augment type-only interface consumers with every exported
    // class in the program (the old issue #240 fallback). Dynamic method
    // calls and method-as-value reads now resolve through the runtime's
    // class-vtable registry; copying all class metadata here multiplied
    // unrelated consumer IR and object size by the whole program.

    // Transitive class closure: pull in classes referenced by fields,
    // declared call results, and parents of already-imported classes.
    // Without the field side of this, a
    // chain like `vm.viewport.scroll.scrollTop` (where vm is
    // `EditorViewModel`, `viewport: ViewportManager`, `scroll:
    // ScrollController`) breaks at the first hop because only
    // `EditorViewModel` lives in `imported_classes` for this
    // module — `receiver_class_name` can't walk through
    // `viewport.scroll` because `ViewportManager` isn't in
    // `class_table` and its field types are unknown. Closing
    // over field types lets `PropertyGet` recursion resolve
    // the receiver class at every step of the chain.
    let mut visited_imports: std::collections::HashSet<String> =
        imported_classes.iter().map(|ic| ic.name.clone()).collect();
    // Issue #26 / #321: a class's `extends` parent must be resolved in
    // the CHILD's own source module — same-named classes in different
    // modules (effect's `Type` in SchemaAST.ts vs ParseResult.ts) are
    // distinct. The by-NAME `visited_imports` dedup above would import
    // only the first `Type` seen and skip the SchemaAST one, so
    // SchemaAST's `OptionalType extends Type` chain loses its real
    // parent's fields. Track parent additions by (path, name) identity
    // so the correct-module parent is pulled in even when its bare
    // name was already visited. Codegen's prefix-disambiguated parent
    // resolver then picks the right one.
    let mut visited_parent_paths: std::collections::HashSet<(String, String)> =
        std::collections::HashSet::new();
    // Worklist of INDICES into `imported_classes` (not names): a name
    // can map to several entries (same-named cross-module classes,
    // refs #26), so we must process the exact entry we added, not the
    // first by-name match.
    let mut closure_worklist: Vec<usize> = (0..imported_classes.len()).collect();
    while let Some(idx) = closure_worklist.pop() {
        if idx >= imported_classes.len() {
            continue;
        }
        let field_types_clone = imported_classes[idx].field_types.clone();
        let method_return_types_clone: Vec<perry_hir::types::Type> = imported_classes[idx]
            .method_return_types
            .iter()
            .chain(imported_classes[idx].static_method_return_types.iter())
            .chain(imported_classes[idx].getter_return_types.iter())
            .cloned()
            .collect();
        let parent_name_clone = imported_classes[idx].parent_name.clone();
        let child_source_prefix = imported_classes[idx].source_prefix.clone();
        let child_src_path = native_module_paths_by_prefix.get(&child_source_prefix);
        // A member heritage (`class X extends ns.Base`) names a property,
        // so its trailing name may be any module's class; a bare name
        // resolves in the child's own scope. A bare global (`extends
        // Error`) lowers to a read of the global object, like
        // `globalThis.Error`, and both mean the global.
        let child_heritage_is_member = child_src_path
            .and_then(|path| ctx.native_modules.get(path))
            .and_then(|module| {
                module
                    .classes
                    .iter()
                    .find(|class| class.name == imported_classes[idx].name)
            })
            .is_some_and(|class| match class.extends_expr.as_deref() {
                Some(
                    perry_hir::Expr::PropertyGet { object, .. }
                    | perry_hir::Expr::IndexGet { object, .. }
                    | perry_hir::Expr::RegionOut { object, .. },
                ) => !matches!(object.as_ref(), perry_hir::Expr::GlobalGet(_)),
                _ => false,
            });
        // Issue #485: include the class's parent in the transitive
        // closure too. Without this, `import { Sub } from 'pkg'` where
        // `Sub extends Base` (and Base lives in another file inside
        // the same package) leaves Base unimported on this side, so
        // codegen builds Sub's per-class shape with zero parent-field
        // contribution. Sub instances allocate too few inline slots
        // and the parent's cross-module ctor's `this.field = …`
        // writes overflow the object header — `f.field` reads
        // undefined on the importing side.
        //
        // `is_parent_ref` marks the entry that came from `extends`
        // (vs a field or return-type reference): parent refs get
        // path-aware resolution + (path,name) dedup so the
        // correct-module parent is imported even past the bare-name
        // dedup. Other refs keep the legacy by-name behavior because
        // codegen's class dispatch table is still name-keyed.
        let mut named_refs = std::collections::BTreeSet::new();
        for ty in field_types_clone
            .iter()
            .chain(method_return_types_clone.iter())
        {
            collect_named_class_refs(ty, &mut named_refs);
        }
        let refs: Vec<(String, bool)> = named_refs
            .into_iter()
            .map(|name| (name, false))
            .chain(parent_name_clone.into_iter().map(|name| (name, true)))
            .collect();
        for (ref_name, is_parent_ref) in refs {
            // #10356, second registration path. The implicit
            // import-walk loop below is not the only way a class the
            // importer never named gets registered under its bare name:
            // this transitive closure pulls in whatever an imported
            // class's FIELD and RETURN types mention. OpenCode's
            // `OpencodeClient` carries `get request(): Request`, so
            // `import { OpencodeClient }` registered `Request` here and
            // `new Request(url, init)` in the importer built the SDK's
            // `class Request extends HeyApiClient` instead of the global.
            //
            // A parent ref is exempt: `class Sub extends Request` really
            // does need its parent's layout registered (#485 — too few
            // inline slots otherwise), and parent refs already resolve
            // path-aware in the child's own module (#26/#321).
            if !is_parent_ref && perry_hir::analysis::is_global_intrinsic_value_name(&ref_name) {
                continue;
            }
            // Resolve the type name in the declaring class's own
            // module before falling back to the legacy global lookup.
            // This includes erased `import type { Result as Local }`
            // bindings, but only consumes their class metadata: it
            // does not create a value binding or module-init edge.
            let scoped_found = child_src_path.and_then(|child_path| {
                let module = ctx.native_modules.get(child_path)?;
                if let Some(class) = module.classes.iter().find(|class| class.name == ref_name) {
                    let canonical_path = class_canonical_path
                        .get(&(class as *const perry_hir::Class as usize))
                        .cloned()
                        .unwrap_or_else(|| child_path.to_string_lossy().into_owned());
                    return Some((canonical_path, class));
                }
                module.imports.iter().find_map(|import| {
                    if import.module_kind != perry_hir::ModuleKind::NativeCompiled {
                        return None;
                    }
                    let resolved_path = import.resolved_path.as_ref()?;
                    import.specifiers.iter().find_map(|specifier| {
                        let (exported_name, local_name) = match specifier {
                            perry_hir::ImportSpecifier::Named { imported, local } => {
                                (imported.as_str(), local.as_str())
                            }
                            perry_hir::ImportSpecifier::Default { local } => {
                                ("default", local.as_str())
                            }
                            perry_hir::ImportSpecifier::Namespace { .. } => return None,
                        };
                        if local_name != ref_name {
                            return None;
                        }
                        let origin_path = all_module_exports
                            .get(resolved_path)
                            .and_then(|exports| exports.get(exported_name))
                            .cloned()
                            .unwrap_or_else(|| resolved_path.clone());
                        let origin_name = all_module_export_origin_names
                            .get(resolved_path)
                            .and_then(|names| names.get(exported_name))
                            .cloned()
                            .unwrap_or_else(|| exported_name.to_string());
                        let class = exported_classes
                            .get(&(origin_path.clone(), origin_name.clone()))
                            .or_else(|| {
                                exported_classes
                                    .get(&(origin_path.clone(), exported_name.to_string()))
                            })
                            .or_else(|| {
                                exported_classes
                                    .get(&(resolved_path.clone(), exported_name.to_string()))
                            })?;
                        let canonical_path = class_canonical_path
                            .get(&(*class as *const perry_hir::Class as usize))
                            .cloned()
                            .unwrap_or(origin_path);
                        Some((canonical_path, *class))
                    })
                })
            });
            // Issue #489: pick the canonical defining path for the
            // parent class (where `class N { ... }` actually lives)
            // rather than the first BTreeMap match by name (which
            // can be a re-export barrel). Without this, drizzle's
            // `MySqlPreparedQuery extends QueryPromise` chain pulls
            // QueryPromise in under `drizzle-orm/index.js` (because
            // `index.js` does `export * from "./query-promise.js"`
            // and sorts before `query-promise.js`), and the dispatch
            // table emits `perry_method_<index_js>__QueryPromise__then`
            // — undefined symbol at link time.
            //
            // Issue #26: for a parent ref, prefer the same-named class
            // in the CHILD's own source module before any global match.
            // A bare parent named like a global that the child's module
            // neither declares nor imports IS that global
            // (`class MissingCredentialError extends Error`). Binding it
            // by name to another module's exported `class Error` made
            // `super(message)` run that class's constructor.
            let global_parent = is_parent_ref
                && !child_heritage_is_member
                && perry_hir::analysis::is_global_intrinsic_value_name(&ref_name);
            let found = scoped_found.or_else(|| {
                if global_parent {
                    return None;
                }
                exported_classes
                    .iter()
                    .find(|((path, cname), class)| {
                        cname == &ref_name
                            && class_canonical_path
                                .get(&(**class as *const perry_hir::Class as usize))
                                .map(|canonical| canonical == path)
                                .unwrap_or(true)
                    })
                    .or_else(|| {
                        exported_classes
                            .iter()
                            .find(|((_, cname), _)| cname == &ref_name)
                    })
                    .map(|((path, _), class)| {
                        // `exported_classes` deliberately carries alias
                        // entries stamped under barrel paths. Selecting
                        // one is valid for scope resolution, but symbols
                        // still live in the defining module.
                        let canonical_path = class_canonical_path
                            .get(&(*class as *const perry_hir::Class as usize))
                            .cloned()
                            .unwrap_or_else(|| path.clone());
                        (canonical_path, *class)
                    })
            });
            // Dedup: parent refs key on (resolved_path, name) so a
            // distinct same-named parent in another module is still
            // imported; all other refs key on name only (legacy).
            if is_parent_ref {
                if let Some((src_path, class)) = &found {
                    let source_prefix = compute_module_prefix(
                        src_path,
                        &ctx.project_root,
                        &ctx.module_prefix_overrides,
                    );
                    let effective_name = if ref_name != class.name {
                        ref_name.as_str()
                    } else {
                        class.name.as_str()
                    };
                    // The initial import walk may already contain this
                    // exact canonical class. A barrel-local child
                    // extending a re-exported parent must not append a
                    // second copy under the barrel path: the later
                    // duplicate would overwrite the correct ctor in
                    // codegen's name-keyed map (OpenTUI's index.node.js
                    // / chunk-node BoxRenderable shape).
                    if imported_classes.iter().any(|imported| {
                        imported.source_prefix == source_prefix
                            && imported.name == class.name
                            && imported.local_alias.as_deref().unwrap_or(&imported.name)
                                == effective_name
                    }) {
                        visited_parent_paths.insert((src_path.clone(), ref_name.clone()));
                        continue;
                    }
                    if !visited_parent_paths.insert((src_path.clone(), ref_name.clone())) {
                        continue;
                    }
                    // Already have an entry under this name from a
                    // DIFFERENT module: still add this (path,name)
                    // variant so codegen can disambiguate, but skip
                    // re-pushing to the worklist by name below.
                } else {
                    continue;
                }
            } else if visited_imports.contains(&ref_name) {
                continue;
            }
            if let Some((src_path, class)) = found {
                let class_prefix = compute_module_prefix(
                    &src_path,
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                );
                // Issue #485: when the child's `parent_name` doesn't
                // match the source class's `class.name` (because the
                // parent was imported via a rename — `import { Base
                // as HBase } from './base.js'` or
                // `export { Base as HBase }` on the source side),
                // expose the stub under the alias the child knows.
                // Without this, codegen's `imported_class_stubs`
                // would register the parent under "Base" while the
                // child's `extends_name` is "HBase", and the
                // packed-keys / slot-index walker fails to traverse
                // the chain.
                let alias = if ref_name != class.name {
                    Some(ref_name.clone())
                } else {
                    None
                };
                imported_classes.push(imported_class_from_hir(
                    class,
                    class_prefix,
                    alias,
                    proven_this_methods_for_import(class, &class_proven_this_methods),
                    proven_this_methods_for_import(class, &class_proven_this_tower_methods),
                ));
                visited_imports.insert(ref_name.clone());
                // Process the entry we just pushed (by index, so a
                // same-named distinct-module class isn't skipped). Refs #26.
                closure_worklist.push(imported_classes.len() - 1);
            }
        }
    }

    if contracts_only {
        return Ok(perry_codegen::CompileOptions {
            imported_classes,
            ..Default::default()
        });
    }

    // Type aliases from all modules
    let type_alias_map = std::sync::Arc::clone(&all_type_aliases);

    // Resolve the CLI's short target name (ios/android/etc.) to
    // an LLVM triple. `None` falls through to the host default
    // inside `compile_module`.
    let resolved_triple = target
        .as_deref()
        .and_then(perry_codegen::resolve_target_triple);
    // ── Feature plumbing ──
    // Set all compile options so the codegen honors
    // the same project configuration. Without this, the
    // auto-optimize feature detection + linker flag
    // construction can't see which modules the program
    // actually uses and strips too much from libperry_stdlib.a.
    let bundled_ext_vec: Vec<(String, String)> = if is_entry {
        bundled_extensions
            .iter()
            .map(|(ext_path, _plugin_id)| {
                let ext_prefix = compute_module_prefix(
                    &ext_path.to_string_lossy(),
                    &ctx.project_root,
                    &ctx.module_prefix_overrides,
                );
                (ext_path.to_string_lossy().to_string(), ext_prefix)
            })
            .collect()
    } else {
        Vec::new()
    };
    let native_module_init_names_vec: Vec<String> = if is_entry {
        non_entry_module_names.clone()
    } else {
        Vec::new()
    };
    let js_module_specifiers_vec: Vec<String> = js_module_specifiers.clone();

    let opts = perry_codegen::CompileOptions {
        target: resolved_triple,
        is_entry_module: is_entry,
        non_entry_module_prefixes,
        thread_literal_module_prefixes: thread_literal_module_prefixes.clone(),
        import_function_prefixes,
        import_function_ffi_aliases,
        import_function_origin_names,
        import_function_v8_specifiers,
        import_function_node_submodule,
        namespace_node_submodules,
        namespace_v8_specifiers,
        namespace_member_prefixes,
        namespace_member_origin_names,
        emit_ir_only: false,
        verify_native_regions,
        disable_buffer_fast_path,
        namespace_imports,
        deferred_namespace_imports,
        namespace_source_prefixes,
        // A module that namespace-imports ITSELF (`import * as Self from
        // "./this-module.ts"`) is its own namespace consumer: its
        // `@__perry_ns_<prefix>` populator must run before its top-level
        // body, because that body may pass the whole namespace to a
        // function that enumerates it. Per-member reads already worked,
        // which is why the undefined value stayed silent.
        namespace_self_import: ctx.native_modules.get(path).is_some_and(|hir_module| {
            hir_module.imports.iter().any(|import| {
                !import.type_only
                    && !import.runtime_erased
                    && !import.is_deferred
                    && import
                        .specifiers
                        .iter()
                        .any(|spec| matches!(spec, perry_hir::ImportSpecifier::Namespace { .. }))
                    && import
                        .resolved_path
                        .as_deref()
                        .is_some_and(|resolved| Path::new(resolved) == path.as_path())
            })
        }),
        namespace_member_nested: namespace_member_nested.into_iter().collect(),
        cjs_interop_namespaces: cjs_interop_namespaces.into_iter().collect(),
        imported_classes,
        constructor_param_counts: Default::default(),
        // Filled per module after the static-shape pre-pass.
        static_shape_ids: Vec::new(),
        program_layout_ordinals: Default::default(),
        program_class_shape_ids: Default::default(),
        program_facts: Default::default(),
        program_layouts: Default::default(),
        gc_effects: std::sync::Arc::clone(&gc_effects),
        object_literal_method_candidates: std::sync::Arc::clone(&object_literal_method_candidates),
        imported_enums,
        imported_async_funcs: imported_async_set,
        type_aliases: type_alias_map,
        imported_func_param_counts: imported_param_counts,
        imported_func_has_rest: imported_has_rest,
        imported_func_synthetic_arguments: imported_synthetic_arguments,
        imported_func_return_types: imported_return_types,
        imported_vars,

        // Feature plumbing
        output_type: args.output_type.clone(),
        disable_constfn_shapes: std::env::var("PERRY_CONSTFN_SHAPE").as_deref() == Ok("0"),
        program_has_worker,
        program_has_thread_agents,
        needs_stdlib: ctx.needs_stdlib,
        program_is_synchronous,
        needs_ui: ctx.needs_ui,
        needs_geisterhand: ctx.needs_geisterhand,
        geisterhand_port: ctx.geisterhand_port,
        enabled_features: compiled_features.clone(),
        native_module_init_names: native_module_init_names_vec,
        js_module_specifiers: js_module_specifiers_vec,
        bundled_extensions: bundled_ext_vec,
        native_library_functions: ffi_functions.clone(),
        i18n_table: i18n_snapshot.clone(),
        fast_math: ctx.fast_math,
        fp_contract_mode: ctx.fp_contract_mode,
        app_metadata: super::super::app_metadata::for_module(
            &ctx.app_metadata,
            path,
            is_entry,
            &args.output_type,
            &native_provider_installs,
        ),
        // Issue #100: namespace_entries empty unless this
        // module is a dynamic-import target; the consumer-side
        // dispatch map is empty unless this module performs
        // dynamic imports.
        namespace_entries: per_module_namespace_entries
            .get(path)
            .cloned()
            .unwrap_or_default(),
        dynamic_import_path_to_prefix: per_module_dyn_import_targets
            .get(path)
            .cloned()
            .unwrap_or_default(),
        nextjs_path_init_modules,
        lazy_path_init_modules,
        deferred_module_prefixes,
        module_init_deps,
        module_deferred_init_deps: Vec::new(),
        module_deferred_readiness: deferred_readiness.get(path).cloned().unwrap_or_default(),
        program_has_tla,
        module_graph_has_tla,
        // Issue #842: signal side-effect-only dynamic-import
        // targets to codegen so it still emits
        // `@__perry_ns_<prefix>` + populator. `dyn_target_paths`
        // is the authoritative set built from every consumer's
        // `import.is_dynamic` resolved paths; `namespace_entries`
        // alone is insufficient because it's empty when the
        // target has no `export` statements.
        is_dynamic_import_target: dyn_target_paths.contains(path),
        namespace_adopts_cjs_exports: cjs_namespace_paths.contains(path),
        // #5247: source-location tracking for the dynamic call-dispatch
        // throw path. Gated by `--debug-symbols` so the default build is
        // unchanged (no source read, no per-call emission). When on, read
        // the module's original source so codegen can map a Call's byte
        // offset to a 1-based line.
        debug_locations: args.debug_symbols,
        // #5247 / #7036: source consulted to turn a node's `byte_offset`
        // into a debug frame or opt-report snippet. For a CommonJS
        // module the offsets are in WRAPPED-source
        // coordinates (perry parsed the injected-IIFE text), so we hand
        // codegen the WRAPPED source — counting newlines up to a wrapped
        // offset against the original would be off by the preamble byte
        // length. `debug_source_line_offset` (below) then converts the
        // wrapped line back to the original line. Non-wrapped modules
        // read the original from disk. Text reports need this source;
        // JSON reports only need the offset already carried by HIR.
        module_source: if args.debug_symbols
            || opt_report_format == Some(OptReportFormat::Text)
            || perry_codegen::fallback_diag::enabled()
            || perry_codegen::verify_facts::enabled()
        {
            match ctx.cjs_wrap_debug_sources.get(path) {
                Some(w) => Some(w.wrapped_source.clone()),
                None => std::fs::read_to_string(path).ok(),
            }
        } else {
            None
        },
        // #5247 (CJS-wrap coordinate skew): the number of newlines the
        // injected wrapper prefix added before the original module body.
        // Codegen subtracts this from the wrapped line number so the
        // rendered location is in original-source coordinates. `0` for
        // non-wrapped modules (and the entire default build).
        debug_source_line_offset: if args.debug_symbols
            || perry_codegen::fallback_diag::enabled()
            || opt_report_format == Some(OptReportFormat::Text)
        {
            ctx.cjs_wrap_debug_sources
                .get(path)
                .map(|w| w.prefix_line_count)
                .unwrap_or(0)
        } else {
            0
        },
    };
    Ok(opts)
}
