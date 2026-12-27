//! `export *` and re-export propagation of the module export maps, to a
//! fixpoint.

use super::super::*;

pub(super) fn propagate<'a>(
    ctx: &CompilationContext,
    native_modules: &'a perry_hir::ModuleMap,
    all_module_export_origin_names: &mut BTreeMap<String, BTreeMap<String, String>>,
    all_module_exports: &mut BTreeMap<String, BTreeMap<String, String>>,
) {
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
    // By module, then name.
    let mut star_export_sources: HashMap<String, HashMap<String, String>> = HashMap::new();
    // Names each module exports by its own `export { .. }` / `export { .. }
    // from` / `export * as ns`. Those shadow every `export *`; the explicit
    // re-export forms only reach `all_module_exports` inside the loop below,
    // so a star must not claim them in the meantime (and then fight the
    // explicit entry forever).
    let mut explicit_exports: HashMap<&Path, HashSet<&str>> = HashMap::new();
    for (path, hir_module) in native_modules {
        let explicit = explicit_exports.entry(path.as_path()).or_default();
        for export in &hir_module.exports {
            let name = match export {
                // A type-only `export { T }` is erased; it shadows nothing.
                perry_hir::Export::Named { local, .. }
                    if hir_module.is_type_only_export_binding(local) =>
                {
                    continue;
                }
                perry_hir::Export::Named { exported, .. }
                | perry_hir::Export::ReExport { exported, .. } => exported,
                perry_hir::Export::NamespaceReExport { name, .. } => name,
                perry_hir::Export::ExportAll { .. } => continue,
            };
            explicit.insert(name.as_str());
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
            let explicit = &explicit_exports[path.as_path()];
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            if let Some(source_exports) = all_module_exports.get(&source_path_str) {
                                let current_exports = all_module_exports.get(&path_str);
                                let current_origin_names =
                                    all_module_export_origin_names.get(&path_str);
                                let source_origin_names =
                                    all_module_export_origin_names.get(&source_path_str);
                                let star_sources = star_export_sources.get(&path_str);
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
                                    let current = current_exports.and_then(|e| e.get(name));
                                    let claimed_by = star_sources.and_then(|s| s.get(name));
                                    // A name this module already exports
                                    // explicitly (or that another `export *`
                                    // claimed first) is not this star's to
                                    // supply.
                                    let owned_here = !explicit.contains(name.as_str())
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
                                    let deep_origin_name = source_origin_names
                                        .and_then(|m| m.get(name))
                                        .unwrap_or(name);
                                    let current_origin_name = current_origin_names
                                        .and_then(|m| m.get(name))
                                        .unwrap_or(name);
                                    // #11275: re-copy whenever the source's
                                    // entry has moved on since we copied it.
                                    if current != Some(origin)
                                        || current_origin_name != deep_origin_name
                                    {
                                        new_export_entries.push((
                                            path_str.clone(),
                                            name.clone(),
                                            origin.clone(),
                                            deep_origin_name.clone(),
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
                    .entry(module_path.clone())
                    .or_default()
                    .entry(name.clone())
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
}
