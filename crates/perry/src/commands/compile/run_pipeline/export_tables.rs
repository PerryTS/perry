//! Program-wide export tables: exported classes, functions, variables and
//! module export maps, with re-exports propagated to a fixpoint.

use super::*;

/// The export tables codegen reads; class entries borrow the final HIR.
pub(super) struct ExportTables<'a> {
    pub(super) exported_classes: BTreeMap<(String, String), &'a perry_hir::Class>,
    pub(super) class_canonical_path: HashMap<usize, String>,
    pub(super) exported_var_names: BTreeSet<(String, String)>,
    pub(super) exported_func_param_counts: BTreeMap<(String, String), usize>,
    pub(super) exported_func_has_rest: BTreeMap<(String, String), bool>,
    pub(super) exported_func_synthetic_arguments: BTreeSet<(String, String)>,
    pub(super) exported_func_return_types: BTreeMap<(String, String), perry_hir::types::Type>,
    pub(super) exported_return_shapes: BTreeMap<(String, String), &'a perry_hir::Class>,
    pub(super) exported_async_funcs: BTreeSet<(String, String)>,
    pub(super) all_module_exports: BTreeMap<String, BTreeMap<String, String>>,
    pub(super) all_module_export_origin_names: BTreeMap<String, BTreeMap<String, String>>,
}

pub(super) fn build<'a>(
    ctx: &CompilationContext,
    native_modules: &'a BTreeMap<PathBuf, perry_hir::Module>,
    exported_object_literals: &mut BTreeMap<
        (String, String),
        perry_codegen::ExportedObjectLiteralCapability,
    >,
    object_literal_writes: BTreeMap<PathBuf, Vec<(String, String)>>,
) -> ExportTables<'a> {
    // Build a map of all exported classes from all modules
    // Key: (resolved_path, class_name) -> Class reference
    let mut exported_classes: BTreeMap<(String, String), &perry_hir::Class> = BTreeMap::new();
    // Issue #489 followup: canonical defining path keyed by HIR class object
    // identity. The
    // re-export propagation loop below adds extra `(re_export_path,
    // class_name)` entries pointing at the same class, and the transitive
    // parent-class closure later picks `exported_classes`'s first BTreeMap
    // match by name — which is whichever path sorts earliest, often a
    // barrel `index.js` rather than the actual defining file. That gives
    // the imported parent class a `source_prefix` of the barrel, and the
    // codegen later emits dispatch references to
    // `perry_method_<barrel>__<Class>__<method>` while the source module
    // defines the symbol under `perry_method_<origin>__<Class>__<method>`
    // — undefined-symbol link error. Drizzle hits this:
    // `mysql-proxy/session.js` calls `.then` on a Promise; perry's name-
    // based dispatch picks `QueryPromise.then` from the transitive parent
    // closure (`MySqlPreparedQuery extends QueryPromise`), but the
    // canonical path is `query-promise.js`, not `index.js` which
    // re-exports it via `export *`.
    // Cached/parallel lowering can reuse a ClassId. An id/name key is still
    // ambiguous for platform siblings with identical class names (OpenTUI's
    // node/bun BoxRenderable variants), while the references stored in
    // `exported_classes` point directly into `native_modules` and therefore
    // have unambiguous addresses for this pipeline run.
    let mut class_canonical_path: std::collections::HashMap<usize, String> =
        std::collections::HashMap::new();
    for (path, hir_module) in native_modules {
        let path_str = path.to_string_lossy().to_string();
        for class in &hir_module.classes {
            // A non-exported class can still escape through an exported
            // method/getter return type. Keep canonical provenance for every
            // class; only the public export lookup below remains export-gated.
            class_canonical_path
                .insert(class as *const perry_hir::Class as usize, path_str.clone());
            if class.is_exported {
                exported_classes.insert((path_str.clone(), class.name.clone()), class);
            }
        }
        // Issue #485: handle `export { Local as Exported }` for classes.
        // Without this, a module that declares `class Hono extends … {}` and
        // re-exports it via `export { Hono as HonoBase }` registers under
        // (path, "Hono") only — but the importer's lookup uses the imported
        // (alias) side: `(path, "HonoBase")`. The miss makes
        // `imported_classes` skip the entry entirely, so the importing module
        // gets no class metadata for HonoBase, no constructor symbol via
        // `imported_class_ctors`, and `super(...)` from a subclass (e.g. the
        // Hono class in hono.js extends HonoBase) silently no-ops — the
        // subclass's `app.fetch` / `app.get` / etc. arrow-class-field methods
        // are never installed onto `this`.
        for export in &hir_module.exports {
            if let perry_hir::Export::Named { local, exported } = export {
                if local == exported {
                    continue;
                }
                if let Some(class) = hir_module
                    .classes
                    .iter()
                    .find(|c| c.name == *local && c.is_exported)
                {
                    exported_classes
                        .entry((path_str.clone(), exported.clone()))
                        .or_insert(class);
                }
            }
        }
    }

    // Set of exported VARIABLES (not functions) — keyed by (module_path, name).
    // Used to distinguish variable getters from function references when an
    // ExternFuncRef appears as a value in an importing module.
    let mut exported_var_names: BTreeSet<(String, String)> = BTreeSet::new();
    // Build a map of all exported functions with their param counts from all modules
    let mut exported_func_param_counts: BTreeMap<(String, String), usize> = BTreeMap::new();
    // Issue #608 — parallel map: which exported functions have a trailing
    // `...rest` parameter. Cross-module call sites consult this to bundle
    // trailing args into a `js_array_alloc(n)` rest array before the call,
    // mirroring the same-module fast path that uses `func_signatures`'s
    // has_rest bit. Without this map, `import { sql } from "pkg"` followed
    // by `sql\`hello ${x}\`` (which the HIR desugars to `sql(stringsArr, x)`)
    // emits a 2-arg call whose callee reads `params` as the raw 2nd arg
    // instead of `[x]`. Sparse map (only `true` entries stored).
    let mut exported_func_has_rest: BTreeMap<(String, String), bool> = BTreeMap::new();
    // #1816: exported functions whose trailing param is the HIR-synthesized
    // `arguments` rest (a body that references `arguments`). These need the
    // cross-module call to bundle ALL passed args into that param (matching
    // `arguments.length` spec semantics), not just the trailing ones — distinct
    // from a real `...rest`. effect's `pipe`/`dual` are the load-bearing case.
    let mut exported_func_synthetic_arguments: BTreeSet<(String, String)> = BTreeSet::new();
    // Build a map of all exported functions with their return types from all modules
    let mut exported_func_return_types: BTreeMap<(String, String), perry_hir::types::Type> =
        BTreeMap::new();
    // #7170 R2: final-HIR return-shape facts for directly exported native
    // functions. Values are content-addressed anonymous-record class names;
    // keys use the declaring path + exported symbol name, exactly like the
    // function return-type metadata beside it. Import resolution later walks
    // aliases/re-exports to this origin key before installing a consumer fact.
    //
    // Harvest all modules before rayon starts codegen so the result is
    // independent of module compile order.
    let mut exported_return_shapes: BTreeMap<(String, String), &perry_hir::Class> = BTreeMap::new();
    // Set of exported functions that were declared `async` in their source module.
    // We track this separately because users routinely write `async function f() { ... }`
    // without an explicit `Promise<T>` annotation, in which case `func.return_type` is the
    // inner type or `Type::Any` and importers can't infer async-ness from the return type alone.
    let mut exported_async_funcs: BTreeSet<(String, String)> = BTreeSet::new();
    for (path, hir_module) in native_modules {
        let path_str = path.to_string_lossy().to_string();
        for (export_name, class_name) in perry_codegen::module_exported_return_shapes(hir_module) {
            if let Some(class) = hir_module
                .classes
                .iter()
                .find(|class| class.name == class_name)
            {
                exported_return_shapes.insert((path_str.clone(), export_name), class);
            }
        }
        for func in &hir_module.functions {
            if func.is_exported {
                exported_func_param_counts
                    .insert((path_str.clone(), func.name.clone()), func.params.len());
                exported_func_return_types.insert(
                    (path_str.clone(), func.name.clone()),
                    func.return_type.clone(),
                );
                if func.is_async {
                    exported_async_funcs.insert((path_str.clone(), func.name.clone()));
                }
                if func.params.last().is_some_and(|p| p.is_rest) {
                    exported_func_has_rest.insert((path_str.clone(), func.name.clone()), true);
                }
                if func
                    .params
                    .last()
                    .is_some_and(|p| p.is_rest && p.name == "arguments")
                {
                    exported_func_synthetic_arguments.insert((path_str.clone(), func.name.clone()));
                }
            }
        }
        // Also register exported_functions aliases (e.g., "default" → actual function)
        // This handles `export default funcName` where the export name differs from the function name
        for (export_name, func_id) in &hir_module.exported_functions {
            if let Some(func) = hir_module.functions.iter().find(|f| f.id == *func_id) {
                let key = (path_str.clone(), export_name.clone());
                exported_func_param_counts
                    .entry(key.clone())
                    .or_insert(func.params.len());
                exported_func_return_types
                    .entry(key.clone())
                    .or_insert_with(|| func.return_type.clone());
                if func.is_async {
                    exported_async_funcs.insert(key.clone());
                }
                if func.params.last().is_some_and(|p| p.is_rest) {
                    exported_func_has_rest.entry(key.clone()).or_insert(true);
                }
                if func
                    .params
                    .last()
                    .is_some_and(|p| p.is_rest && p.name == "arguments")
                {
                    exported_func_synthetic_arguments.insert(key);
                }
            }
        }
        // Debug: print superstruct exports
        if path_str.contains("superstruct") {
            eprintln!(
                "[DEBUG] superstruct: {} functions ({} exported), {} exported_functions entries",
                hir_module.functions.len(),
                hir_module
                    .functions
                    .iter()
                    .filter(|f| f.is_exported)
                    .count(),
                hir_module.exported_functions.len()
            );
            for (name, _fid) in &hir_module.exported_functions {
                eprintln!("[DEBUG]   exported_function: {}", name);
            }
        }

        // Also scan init statements for exported closures (arrow functions assigned to const)
        // These are in exported_objects but not in functions, so they need param counts too
        let exported_set: std::collections::HashSet<&String> =
            hir_module.exported_objects.iter().collect();
        for stmt in perry_codegen::codegen::entry_outline::logical_entry_stmts(hir_module) {
            if let perry_hir::ir::Stmt::Let {
                name,
                init: Some(expr),
                ..
            } = stmt
            {
                if exported_set.contains(name) {
                    if let perry_hir::ir::Expr::Closure {
                        params,
                        return_type,
                        is_async,
                        ..
                    } = expr
                    {
                        exported_func_param_counts
                            .insert((path_str.clone(), name.clone()), params.len());
                        exported_func_return_types
                            .insert((path_str.clone(), name.clone()), return_type.clone());
                        if *is_async {
                            exported_async_funcs.insert((path_str.clone(), name.clone()));
                        }
                        if params.last().is_some_and(|p| p.is_rest) {
                            exported_func_has_rest.insert((path_str.clone(), name.clone()), true);
                        }
                    }
                }
            }
        }
    }

    // Populate exported_var_names: closures-assigned-to-const are in BOTH
    // `exported_objects` and `exported_func_param_counts`, but their
    // `perry_fn_<src>__<name>` symbol is a ZERO-arg getter (returns the
    // global closure pointer), not the function body — so at call sites
    // we still need to fetch the value via the getter and then closure-call.
    // The `is_function_alias` exclusion keeps `function foo(){}` decls out
    // (their perry_fn_<…> symbol IS the function body).
    for (path, hir_module) in native_modules {
        let path_str = path.to_string_lossy().to_string();
        let is_function_decl: std::collections::HashSet<&String> = hir_module
            .functions
            .iter()
            .filter(|f| f.is_exported)
            .map(|f| &f.name)
            .collect();
        // Alias exports bound to DECLARED functions (`export const decodeSync =
        // decodeUnknownSync` / `export { impl as api }`) land in BOTH
        // `exported_objects` and `exported_functions` (HIR records the alias
        // with the origin FuncId, gated on `lookup_func`, so const-closures
        // never appear here). Their cross-module symbol resolves through
        // origin-name mapping to the FUNCTION BODY, not a var getter —
        // classifying them as vars made consumers 0-arg "getter"-call the
        // symbol, silently EXECUTING the function at import-read time
        // (Effect's `decodeSync` ran `decodeUnknownSync(undefined)` during
        // module init → "Cannot read properties of undefined (reading
        // 'checks')").
        let function_alias_names: std::collections::HashSet<&String> = hir_module
            .exported_functions
            .iter()
            .map(|(n, _)| n)
            .collect();
        for obj_name in &hir_module.exported_objects {
            if is_function_decl.contains(obj_name) || function_alias_names.contains(obj_name) {
                continue;
            }
            let key = (path_str.clone(), obj_name.clone());
            exported_var_names.insert(key);
        }

        // Named imports from native modules are runtime values, including when
        // this module only forwards them. They have no user `Let`, so they do
        // not appear in `exported_objects`; classify their public names as
        // getter-backed exports explicitly. Codegen emits the corresponding
        // native-cell getter from the HIR Import + Export pair.
        for export in &hir_module.exports {
            let perry_hir::Export::Named { local, exported } = export else {
                continue;
            };
            let is_named_native_import = hir_module.imports.iter().any(|import| {
                import.has_native_value_bindings()
                    && import.specifiers.iter().any(|specifier| {
                        matches!(
                            specifier,
                            perry_hir::ImportSpecifier::Named {
                                local: import_local,
                                ..
                            } if import_local == local
                        )
                    })
            });
            if is_named_native_import {
                exported_var_names.insert((path_str.clone(), exported.clone()));
            }
        }
    }

    // Build a map of all exports from all modules: module_path -> HashMap<export_name, origin_module_path>
    // This is used for namespace imports (`import * as X from './module'`) to resolve all exports
    let mut all_module_exports: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    // Issue #678: parallel map carrying the *origin name* alongside the
    // origin path. When `ink/build/index.js` says `export { default as
    // render } from './render.js'`, `all_module_exports[ink_path]["render"]
    // = render_js_path` and `all_module_export_origin_names[ink_path]
    // ["render"] = "default"`. The codegen consumer of an import that
    // resolves through this chain forms `perry_fn_<render_js>__default`
    // instead of `perry_fn_<render_js>__render` — without it the linker
    // fails on the missing `_perry_fn_<render_js>__render` symbol.
    let mut all_module_export_origin_names: BTreeMap<String, BTreeMap<String, String>> =
        BTreeMap::new();
    for (path, hir_module) in native_modules {
        let path_str = path.to_string_lossy().to_string();
        let exports = all_module_exports.entry(path_str.clone()).or_default();
        // `is_exported` and `exported_objects` also mark PRIVATE backing names
        // that need cross-module symbols. For `function _null() {}; export {
        // _null as null }`, `_null` is link-visible but is not a public module
        // export. Derive the namespace surface from the consumer-visible side
        // of `Export::Named` so an alias does not publish both names (#8904).
        let public_named_exports: std::collections::HashSet<&str> = hir_module
            .exports
            .iter()
            .filter_map(|export| match export {
                perry_hir::Export::Named { exported, .. } => Some(exported.as_str()),
                _ => None,
            })
            .collect();
        // Exported functions
        for func in &hir_module.functions {
            if func.is_exported && public_named_exports.contains(func.name.as_str()) {
                exports.insert(func.name.clone(), path_str.clone());
            }
        }
        // Exported objects (export const x = { ... })
        for obj_name in &hir_module.exported_objects {
            if public_named_exports.contains(obj_name.as_str()) {
                exports.insert(obj_name.clone(), path_str.clone());
            }
        }
        // Exported classes
        for class in &hir_module.classes {
            if class.is_exported && public_named_exports.contains(class.name.as_str()) {
                exports.insert(class.name.clone(), path_str.clone());
            }
        }
        // Exported enums
        for en in &hir_module.enums {
            if en.is_exported && public_named_exports.contains(en.name.as_str()) {
                exports.insert(en.name.clone(), path_str.clone());
            }
        }
        // `export type X` / `export interface X` still lower to an
        // `Export::Named` (so type re-export chains resolve), but they are
        // TYPE-ONLY — erased at runtime, with no `perry_fn_*` symbol. They must
        // not enter the runtime export set: that set drives `import * as ns`
        // materialization (Object.keys/for-in), and a phantom type name there
        // resolves to a bogus closure value that breaks consumers enumerating
        // the namespace (drizzle's `drizzle(pool, { schema })`, where the schema
        // module also `export type Customer = …` alongside the real tables).
        // Named exports (export { foo, bar as baz })
        for export in &hir_module.exports {
            if let perry_hir::Export::Named { local, exported } = export {
                if hir_module.is_type_only_export_binding(local) {
                    continue;
                }
                exports.insert(exported.clone(), path_str.clone());
                // #1758: a LOCAL renamed export of a CLASS
                // (`export { Number$ as Number }`, no `from`) must record the
                // origin (local) name so importers resolve `ns.Number` to the
                // defining class `Number$`. The re-export propagation loop below
                // only records origin names for cross-module
                // `export { X as Y } from "src"`. Without this, the
                // namespace-member class value-read (property_get.rs) looks up
                // `class_ids["Number"]` (the export alias) — a miss — and
                // `S.Number` falls back to the global `Number`, losing all
                // inherited statics (effect's `S.Number.ast` → undefined →
                // Schema decode crash). Declared functions need the same origin
                // mapping when a public alias collides with another local body
                // (`Record3 as Record` beside an unrelated local `Record`), and
                // when a binding aliases one (`export const addRef = add`), so
                // importers see `add`'s one function object under both names.
                // Variable/closure exports remain on the public getter ABI.
                if let Some(origin) = hir_module.declared_export_origin(local, exported) {
                    all_module_export_origin_names
                        .entry(path_str.clone())
                        .or_default()
                        .insert(exported.clone(), origin.clone());
                }
            }
            // A namespace re-export is itself a runtime value export. Record
            // the declaring module as its origin so `export *` barrels carry
            // the namespace name forward and named-import analysis can walk
            // back to the `NamespaceReExport` that defines its shape.
            if let perry_hir::Export::NamespaceReExport { name, .. } = export {
                exports.insert(name.clone(), path_str.clone());
            }
            // ReExport is handled in the propagation loop below (avoids borrow issues)
        }
    }

    // Propagate exports through ExportAll and ReExport chains.
    //
    // #11275: which `export *` source supplied each star-provided entry.
    // An entry copied through `export *` must keep TRACKING its source: the
    // source's own entry can still be refined by a later iteration (its
    // `export { x }` of an imported `x` first records the source module
    // itself as the origin, and only the next pass walks it to the module
    // that declares `x`). Copying once and never revisiting left the barrel
    // pointing at the intermediate module, where `x` is not declared, so
    // the var/function classification missed and importers of the barrel
    // got the intermediate module's zero-arg getter wrapped as a function.
    // Names a module exports explicitly are never recorded here: those
    // shadow `export *` and must not be overwritten.
    let mut star_export_sources: BTreeMap<(String, String), String> = BTreeMap::new();
    // Names each module exports by its own `export { .. }` / `export { .. }
    // from` / `export * as ns`. Those shadow every `export *`; the explicit
    // re-export forms only reach `all_module_exports` inside the loop below,
    // so a star must not claim them in the meantime (and then fight the
    // explicit entry forever).
    let mut explicit_exports: BTreeSet<(String, String)> = BTreeSet::new();
    for (path, hir_module) in native_modules {
        let path_str = path.to_string_lossy().to_string();
        for export in &hir_module.exports {
            let name = match export {
                // A type-only `export { T }` is erased; it shadows nothing.
                perry_hir::Export::Named { local, .. }
                    if hir_module.is_type_only_export_binding(local) =>
                {
                    continue
                }
                perry_hir::Export::Named { exported, .. }
                | perry_hir::Export::ReExport { exported, .. } => exported,
                perry_hir::Export::NamespaceReExport { name, .. } => name,
                perry_hir::Export::ExportAll { .. } => continue,
            };
            explicit_exports.insert((path_str.clone(), name.clone()));
        }
    }
    loop {
        // (module_path, export_name, origin_path, origin_name_in_origin,
        // star_source). The fourth tuple element drives Issue #678's
        // per-export origin-name map: when a re-export renames a name across
        // a hop (`export { default as render } from './render.js'`), the
        // consumer must use the *origin* name (`default`) as the symbol
        // suffix, not the consumer-visible one (`render`). The fifth is the
        // `export *` source when the entry came through one (#11275).
        let mut new_export_entries: Vec<(String, String, String, String, Option<String>)> =
            Vec::new();
        for (path, hir_module) in native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            if let Some(source_exports) = all_module_exports.get(&source_path_str) {
                                let current_exports = all_module_exports.get(&path_str);
                                for (name, origin) in source_exports {
                                    // ESM semantics: `export * from "src"`
                                    // re-exports every named export EXCEPT
                                    // `default`. Leaking it made barrels
                                    // claim a default binding they never
                                    // define, which breaks the #4872
                                    // has-default probe that decides whether
                                    // a default import can bind to
                                    // `perry_fn_<src>__default`.
                                    if name == "default" {
                                        continue;
                                    }
                                    let star_key = (path_str.clone(), name.clone());
                                    let current = current_exports.and_then(|e| e.get(name));
                                    let claimed_by = star_export_sources.get(&star_key);
                                    // A name this module already exports
                                    // explicitly (or that another `export *`
                                    // claimed first) is not this star's to
                                    // supply.
                                    let owned_here = !explicit_exports.contains(&star_key)
                                        && match claimed_by {
                                            Some(claimed) => claimed == &source_path_str,
                                            None => current.is_none(),
                                        };
                                    if !owned_here {
                                        continue;
                                    }
                                    // `export * from "src"` doesn't
                                    // rename — origin_name == export_name.
                                    // But if `src` itself remapped this
                                    // name (e.g. `export { default as
                                    // foo } from './x.js'`), propagate
                                    // the deeper origin name across this
                                    // transitive hop.
                                    let deep_origin_name = all_module_export_origin_names
                                        .get(&source_path_str)
                                        .and_then(|m| m.get(name))
                                        .cloned()
                                        .unwrap_or_else(|| name.clone());
                                    let current_origin_name = all_module_export_origin_names
                                        .get(&path_str)
                                        .and_then(|m| m.get(name))
                                        .cloned()
                                        .unwrap_or_else(|| name.clone());
                                    // #11275: re-copy whenever the source's
                                    // entry has moved on since we copied it.
                                    if current != Some(origin)
                                        || current_origin_name != deep_origin_name
                                    {
                                        new_export_entries.push((
                                            path_str.clone(),
                                            name.clone(),
                                            origin.clone(),
                                            deep_origin_name,
                                            Some(source_path_str.clone()),
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            if let Some(source_exports) = all_module_exports.get(&source_path_str) {
                                if let Some(origin) = source_exports.get(imported) {
                                    let current_exports = all_module_exports.get(&path_str);
                                    let already_correct = current_exports
                                        .and_then(|e| e.get(exported.as_str()))
                                        .map(|v| v == origin)
                                        .unwrap_or(false);
                                    if !already_correct {
                                        // Walk one more hop: if `src` itself
                                        // remapped `imported` to a deeper
                                        // origin name (`src` did its own
                                        // `export { default as imported }
                                        // from "..."`), record THAT deeper
                                        // name so the consumer's symbol-suffix
                                        // resolution skips both hops.
                                        let deep_origin_name = all_module_export_origin_names
                                            .get(&source_path_str)
                                            .and_then(|m| m.get(imported))
                                            .cloned()
                                            .unwrap_or_else(|| imported.clone());
                                        new_export_entries.push((
                                            path_str.clone(),
                                            exported.clone(),
                                            origin.clone(),
                                            deep_origin_name,
                                            None,
                                        ));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::Named { local, exported } => {
                        // Check if this local was imported from another module
                        for import in &hir_module.imports {
                            for spec in &import.specifiers {
                                let (matches, imported_name) = match spec {
                                    perry_hir::ImportSpecifier::Named { local: l, imported } => {
                                        (l == local, imported.clone())
                                    }
                                    perry_hir::ImportSpecifier::Default { local: l } => {
                                        (l == local, "default".to_string())
                                    }
                                    _ => (false, String::new()),
                                };
                                if matches {
                                    if let Some((resolved_source, _)) =
                                        resolve_import_with_context(&import.source, path, &ctx)
                                    {
                                        let source_path_str =
                                            resolved_source.to_string_lossy().to_string();
                                        if let Some(source_exports) =
                                            all_module_exports.get(&source_path_str)
                                        {
                                            if let Some(origin) = source_exports.get(&imported_name)
                                            {
                                                let current_exports =
                                                    all_module_exports.get(&path_str);
                                                let already_correct = current_exports
                                                    .and_then(|e| e.get(exported.as_str()))
                                                    .map(|v| v == origin)
                                                    .unwrap_or(false);
                                                if !already_correct {
                                                    let deep_origin_name =
                                                        all_module_export_origin_names
                                                            .get(&source_path_str)
                                                            .and_then(|m| m.get(&imported_name))
                                                            .cloned()
                                                            .unwrap_or_else(|| {
                                                                imported_name.clone()
                                                            });
                                                    new_export_entries.push((
                                                        path_str.clone(),
                                                        exported.clone(),
                                                        origin.clone(),
                                                        deep_origin_name,
                                                        None,
                                                    ));
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if new_export_entries.is_empty() {
            break;
        }
        for (module_path, name, origin, origin_name, star_source) in new_export_entries {
            if let Some(star_source) = star_source {
                // First `export *` to supply a name keeps it; a later star
                // offering the same name is the ambiguous case ESM drops,
                // and letting it overwrite would never reach a fixpoint.
                let claimed = star_export_sources
                    .entry((module_path.clone(), name.clone()))
                    .or_insert_with(|| star_source.clone());
                if *claimed != star_source {
                    continue;
                }
            }
            all_module_exports
                .entry(module_path.clone())
                .or_default()
                .insert(name.clone(), origin);
            // Only record the origin-name entry when it actually differs
            // from the export name (the common identity case is implicit —
            // the codegen helper falls back to the imported name when no
            // entry is present). This keeps the map sparse and easy to
            // reason about. A refined entry (#11275) can also move back to
            // the identity case, so drop a stale rename then.
            if origin_name != name {
                all_module_export_origin_names
                    .entry(module_path)
                    .or_default()
                    .insert(name, origin_name);
            } else if let Some(names) = all_module_export_origin_names.get_mut(&module_path) {
                names.remove(&name);
            }
        }
    }

    // A spilled builder can gain a source-named key in an importing module
    // (a declared-but-uninitialized export is absent until its first write).
    // Nominate that post-initialization content through the SAME layout seed
    // path. This is a prediction, not an execution/order proof: exact layout
    // equality at every call rejects an untaken or differently ordered add.
    for (path, writes) in &object_literal_writes {
        let Some(module) = native_modules.get(path) else {
            continue;
        };
        for (binding, key) in writes {
            for import in &module.imports {
                if import.type_only || import.runtime_erased {
                    continue;
                }
                let Some(resolved) = &import.resolved_path else {
                    continue;
                };
                let imported = import
                    .specifiers
                    .iter()
                    .find_map(|specifier| match specifier {
                        perry_hir::ImportSpecifier::Named { imported, local }
                            if local == binding =>
                        {
                            Some(imported.as_str())
                        }
                        perry_hir::ImportSpecifier::Default { local } if local == binding => {
                            Some("default")
                        }
                        _ => None,
                    });
                let Some(imported) = imported else {
                    continue;
                };
                let origin = all_module_exports
                    .get(resolved)
                    .and_then(|m| m.get(imported))
                    .unwrap_or(resolved);
                let name = all_module_export_origin_names
                    .get(resolved)
                    .and_then(|m| m.get(imported))
                    .map(String::as_str)
                    .unwrap_or(imported);
                let Some(capability) =
                    exported_object_literals.get_mut(&(origin.clone(), name.to_string()))
                else {
                    continue;
                };
                let Some(shape) = capability.final_shape.as_mut() else {
                    continue;
                };
                // The physical inline bound is already full; appended keys
                // are boxed spill lanes and cannot alter its representation.
                if shape.live >= shape.key_count || capability.field_names.contains(key) {
                    continue;
                }
                shape.keys.extend_from_slice(key.as_bytes());
                shape.keys.push(0);
                shape.key_count += 1;
                capability.field_names.push(key.clone());
            }
        }
    }

    // Also propagate exported_func_param_counts AND exported_func_has_rest
    // through ExportAll/ReExport/Named chains.
    //
    // Drizzle-sqlite blocker: pre-fix the rest-only table only carried entries
    // for the SOURCE module of the function declaration (e.g.
    // `drizzle-orm/better-sqlite3/driver.js::drizzle`), so when a downstream
    // module re-exported it via `export * from "./driver.js"` (the canonical
    // npm-package barrel pattern in `drizzle-orm/better-sqlite3/index.js`),
    // the re-exported entry was never written. Consumers importing `drizzle`
    // from `"drizzle-orm/better-sqlite3"` (resolving to index.js) looked up
    // `(index.js, "drizzle")` in `exported_func_has_rest`, missed → no rest
    // bundling at the call site → `function drizzle(...params)` ran with
    // `params` as raw f64 args instead of a bundled array → `params[0]`
    // indexed into a non-array and read undefined. Symptom: `drizzle(sqlite)`
    // saw `params[0] === undefined`, took the `params[0] === void 0` branch
    // and constructed a fresh `new Client()` (heap wrapper, NOT the
    // small-handle Database the user passed), and every downstream
    // `this.client.prepare(...)` failed with `prepare is not a function`.
    // Refs #645 deeper followup, #488.
    loop {
        let mut new_func_entries: Vec<((String, String), usize, bool)> = Vec::new();
        for (path, hir_module) in native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, func_name), &param_count) in &exported_func_param_counts
                            {
                                if src_path == &source_path_str {
                                    let key = (path_str.clone(), func_name.clone());
                                    if !exported_func_param_counts.contains_key(&key) {
                                        let has_rest = exported_func_has_rest
                                            .get(&(src_path.clone(), func_name.clone()))
                                            .copied()
                                            .unwrap_or(false);
                                        new_func_entries.push((key, param_count, has_rest));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, func_name), &param_count) in &exported_func_param_counts
                            {
                                if src_path == &source_path_str && func_name == imported {
                                    let key = (path_str.clone(), exported.clone());
                                    if !exported_func_param_counts.contains_key(&key) {
                                        let has_rest = exported_func_has_rest
                                            .get(&(src_path.clone(), func_name.clone()))
                                            .copied()
                                            .unwrap_or(false);
                                        new_func_entries.push((key, param_count, has_rest));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::Named { local, exported } => {
                        for import in &hir_module.imports {
                            for spec in &import.specifiers {
                                let (matches, imported_name) = match spec {
                                    perry_hir::ImportSpecifier::Named { local: l, imported } => {
                                        (l == local, imported.clone())
                                    }
                                    perry_hir::ImportSpecifier::Default { local: l } => {
                                        (l == local, "default".to_string())
                                    }
                                    _ => (false, String::new()),
                                };
                                if matches {
                                    if let Some((resolved_source, _)) =
                                        resolve_import_with_context(&import.source, path, &ctx)
                                    {
                                        let source_path_str =
                                            resolved_source.to_string_lossy().to_string();
                                        let key_src = (source_path_str, imported_name);
                                        if let Some(&param_count) =
                                            exported_func_param_counts.get(&key_src)
                                        {
                                            let key = (path_str.clone(), exported.clone());
                                            if !exported_func_param_counts.contains_key(&key) {
                                                let has_rest = exported_func_has_rest
                                                    .get(&key_src)
                                                    .copied()
                                                    .unwrap_or(false);
                                                new_func_entries.push((key, param_count, has_rest));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if new_func_entries.is_empty() {
            break;
        }
        for (key, param_count, has_rest) in new_func_entries {
            exported_func_param_counts.insert(key.clone(), param_count);
            if has_rest {
                exported_func_has_rest.insert(key, true);
            }
        }
    }

    // Propagate exported_func_return_types through ExportAll/ReExport/Named chains.
    // exported_async_funcs is propagated in the same loop so that re-exported async
    // functions remain marked async at every step in the chain.
    loop {
        let mut new_func_entries: Vec<((String, String), perry_hir::types::Type)> = Vec::new();
        let mut new_async_entries: Vec<(String, String)> = Vec::new();
        for (path, hir_module) in native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, func_name), return_type) in &exported_func_return_types
                            {
                                if src_path == &source_path_str {
                                    let key = (path_str.clone(), func_name.clone());
                                    if !exported_func_return_types.contains_key(&key) {
                                        new_func_entries.push((key.clone(), return_type.clone()));
                                    }
                                    let async_key = (source_path_str.clone(), func_name.clone());
                                    let propagated_async_key =
                                        (path_str.clone(), func_name.clone());
                                    if exported_async_funcs.contains(&async_key)
                                        && !exported_async_funcs.contains(&propagated_async_key)
                                    {
                                        new_async_entries.push(propagated_async_key);
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, func_name), return_type) in &exported_func_return_types
                            {
                                if src_path == &source_path_str && func_name == imported {
                                    let key = (path_str.clone(), exported.clone());
                                    if !exported_func_return_types.contains_key(&key) {
                                        new_func_entries.push((key.clone(), return_type.clone()));
                                    }
                                    let async_key = (source_path_str.clone(), func_name.clone());
                                    let propagated_async_key = (path_str.clone(), exported.clone());
                                    if exported_async_funcs.contains(&async_key)
                                        && !exported_async_funcs.contains(&propagated_async_key)
                                    {
                                        new_async_entries.push(propagated_async_key);
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::Named { local, exported } => {
                        for import in &hir_module.imports {
                            for spec in &import.specifiers {
                                let (matches, imported_name) = match spec {
                                    perry_hir::ImportSpecifier::Named { local: l, imported } => {
                                        (l == local, imported.clone())
                                    }
                                    perry_hir::ImportSpecifier::Default { local: l } => {
                                        (l == local, "default".to_string())
                                    }
                                    _ => (false, String::new()),
                                };
                                if matches {
                                    if let Some((resolved_source, _)) =
                                        resolve_import_with_context(&import.source, path, &ctx)
                                    {
                                        let source_path_str =
                                            resolved_source.to_string_lossy().to_string();
                                        let key_src = (source_path_str, imported_name);
                                        if let Some(return_type) =
                                            exported_func_return_types.get(&key_src)
                                        {
                                            let key = (path_str.clone(), exported.clone());
                                            if !exported_func_return_types.contains_key(&key) {
                                                new_func_entries
                                                    .push((key.clone(), return_type.clone()));
                                            }
                                            let propagated_async_key =
                                                (path_str.clone(), exported.clone());
                                            if exported_async_funcs.contains(&key_src)
                                                && !exported_async_funcs
                                                    .contains(&propagated_async_key)
                                            {
                                                new_async_entries.push(propagated_async_key);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if new_func_entries.is_empty() && new_async_entries.is_empty() {
            break;
        }
        for (key, return_type) in new_func_entries {
            exported_func_return_types.insert(key, return_type);
        }
        for key in new_async_entries {
            exported_async_funcs.insert(key);
        }
    }

    // Propagate class re-exports through ExportAll/ReExport/Named chains
    loop {
        let mut new_entries: Vec<((String, String), &perry_hir::Class)> = Vec::new();
        for (path, hir_module) in native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, class_name), class) in &exported_classes {
                                if src_path == &source_path_str {
                                    let key = (path_str.clone(), class_name.clone());
                                    if !exported_classes.contains_key(&key) {
                                        new_entries.push((key, *class));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, class_name), class) in &exported_classes {
                                if src_path == &source_path_str && class_name == imported {
                                    let key = (path_str.clone(), exported.clone());
                                    if !exported_classes.contains_key(&key) {
                                        new_entries.push((key, *class));
                                    }
                                }
                            }
                        }
                    }
                    perry_hir::Export::Named { local, exported } => {
                        for import in &hir_module.imports {
                            for spec in &import.specifiers {
                                let (matches, imported_name) = match spec {
                                    perry_hir::ImportSpecifier::Named { local: l, imported } => {
                                        (l == local, imported.clone())
                                    }
                                    perry_hir::ImportSpecifier::Default { local: l } => {
                                        (l == local, "default".to_string())
                                    }
                                    _ => (false, String::new()),
                                };
                                if matches {
                                    if let Some((resolved_source, _)) =
                                        resolve_import_with_context(&import.source, path, &ctx)
                                    {
                                        let source_path_str =
                                            resolved_source.to_string_lossy().to_string();
                                        let key_src = (source_path_str, imported_name);
                                        if let Some(class) = exported_classes.get(&key_src) {
                                            let key = (path_str.clone(), exported.clone());
                                            if !exported_classes.contains_key(&key) {
                                                new_entries.push((key, *class));
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
        }
        if new_entries.is_empty() {
            break;
        }
        for (key, class) in new_entries {
            exported_classes.insert(key, class);
        }
    }
    ExportTables {
        exported_classes,
        class_canonical_path,
        exported_var_names,
        exported_func_param_counts,
        exported_func_has_rest,
        exported_func_synthetic_arguments,
        exported_func_return_types,
        exported_return_shapes,
        exported_async_funcs,
        all_module_exports,
        all_module_export_origin_names,
    }
}
