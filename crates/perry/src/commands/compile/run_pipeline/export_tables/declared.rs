//! What each module declares it exports: classes, functions with their
//! signature facts, variables, and the module export maps.

use super::super::super::pass_results::FactsOf;
use super::super::*;
use super::{ClassAt, Tables};

pub(super) fn module_exports<'a>(
    native_modules: &'a perry_hir::ModuleMap,
    all_module_export_origin_names: &mut BTreeMap<String, BTreeMap<String, String>>,
    all_module_exports: &mut BTreeMap<String, BTreeMap<String, String>>,
) {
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
}

pub(super) fn variables<'a>(
    native_modules: &'a perry_hir::ModuleMap,
    exported_var_names: &mut BTreeSet<(String, String)>,
) {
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
}

pub(super) fn functions<'a>(
    ctx: &CompilationContext,
    native_modules: &'a perry_hir::ModuleMap,
    tables: &mut Tables,
    exported_return_shapes: &mut BTreeMap<(String, String), &'a perry_hir::Class>,
) -> Result<()> {
    let Tables {
        exported_func_param_counts,
        exported_func_has_rest,
        exported_func_synthetic_arguments,
        exported_func_rest_and_arguments,
        exported_func_receivers,
        exported_func_return_types,
        ..
    } = tables;
    let kept = ctx.pass_results.clone();
    let kept = kept.as_deref().map(|kept| &kept.facts.return_shapes);
    for (path, hir_module) in native_modules {
        let path_str = path.to_string_lossy().to_string();
        let shapes = FactsOf::of(kept, path, ctx.final_identities.get(path), || {
            perry_codegen::module_exported_return_shapes(hir_module)
        })?;
        for (export_name, class_name) in shapes {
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
                exported_func_receivers.insert(
                    (path_str.clone(), func.name.clone()),
                    perry_codegen::ExportReceiver::of_function(func),
                );
                if params_have_rest_and_arguments(&func.params) {
                    exported_func_has_rest.insert((path_str.clone(), func.name.clone()), true);
                    exported_func_rest_and_arguments.insert((path_str.clone(), func.name.clone()));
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
                if func.params.last().is_some_and(|p| p.is_rest) {
                    exported_func_has_rest.entry(key.clone()).or_insert(true);
                }
                if func
                    .params
                    .last()
                    .is_some_and(|p| p.is_rest && p.name == "arguments")
                {
                    exported_func_synthetic_arguments.insert(key.clone());
                }
                exported_func_receivers.insert(
                    key.clone(),
                    perry_codegen::ExportReceiver::of_function(func),
                );
                if params_have_rest_and_arguments(&func.params) {
                    exported_func_has_rest.entry(key.clone()).or_insert(true);
                    exported_func_rest_and_arguments.insert(key);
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
                mutable,
                init: Some(expr),
                ..
            } = stmt
            {
                if exported_set.contains(name) {
                    if let (false, Some(receiver)) = (
                        *mutable,
                        perry_codegen::ExportReceiver::of_initializer(expr),
                    ) {
                        exported_func_receivers.insert((path_str.clone(), name.clone()), receiver);
                    }
                    if let perry_hir::ir::Expr::Closure {
                        params,
                        return_type,
                        ..
                    } = expr
                    {
                        exported_func_param_counts
                            .insert((path_str.clone(), name.clone()), params.len());
                        exported_func_return_types
                            .insert((path_str.clone(), name.clone()), return_type.clone());
                        if params.last().is_some_and(|p| p.is_rest) {
                            exported_func_has_rest.insert((path_str.clone(), name.clone()), true);
                        }
                    }
                }
            }
        }
    }
    if let Some(kept) = kept {
        kept.finish("return shapes", |path| native_modules.contains_key(path));
    }
    Ok(())
}

pub(super) fn classes(
    native_modules: &perry_hir::ModuleMap,
    class_canonical_path: &mut HashMap<usize, String>,
    classes: &mut BTreeMap<(String, String), ClassAt>,
) {
    for (module, (path, hir_module)) in native_modules.iter().enumerate() {
        let path_str = path.to_string_lossy().to_string();
        for (position, class) in hir_module.classes.iter().enumerate() {
            // A non-exported class can still escape through an exported
            // method/getter return type. Keep canonical provenance for every
            // class; only the public export lookup below remains export-gated.
            class_canonical_path
                .insert(class as *const perry_hir::Class as usize, path_str.clone());
            if class.is_exported {
                let at = ClassAt {
                    module,
                    class: position,
                };
                classes.insert((path_str.clone(), class.name.clone()), at);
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
                    .position(|c| c.name == *local && c.is_exported)
                {
                    classes
                        .entry((path_str.clone(), exported.clone()))
                        .or_insert(ClassAt { module, class });
                }
            }
        }
    }
}

/// A real `...rest` followed by the synthesized `arguments` slot (which then
/// is not `is_rest`): a cross-module call bundles two arrays.
fn params_have_rest_and_arguments(params: &[perry_hir::Param]) -> bool {
    params
        .last()
        .is_some_and(|p| p.arguments_object.is_some() && !p.is_rest)
        && params
            .iter()
            .any(|p| p.is_rest && p.arguments_object.is_none())
}
