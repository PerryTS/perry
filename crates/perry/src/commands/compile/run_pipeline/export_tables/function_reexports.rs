//! Re-export propagation of exported function signature facts: parameter
//! counts, rest parameters, return types and async-ness.

use super::super::*;

pub(super) fn propagate_return_types<'a>(
    ctx: &CompilationContext,
    native_modules: &'a BTreeMap<PathBuf, perry_hir::Module>,
    exported_func_return_types: &mut BTreeMap<(String, String), perry_hir::types::Type>,
) {
    // Propagate exported_func_return_types through ExportAll/ReExport/Named chains.
    loop {
        let mut new_func_entries: Vec<((String, String), perry_hir::types::Type)> = Vec::new();
        for (path, hir_module) in native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, func_name), return_type) in
                                exported_func_return_types.iter()
                            {
                                if src_path == &source_path_str {
                                    let key = (path_str.clone(), func_name.clone());
                                    if !exported_func_return_types.contains_key(&key) {
                                        new_func_entries.push((key.clone(), return_type.clone()));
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
                            for ((src_path, func_name), return_type) in
                                exported_func_return_types.iter()
                            {
                                if src_path == &source_path_str && func_name == imported {
                                    let key = (path_str.clone(), exported.clone());
                                    if !exported_func_return_types.contains_key(&key) {
                                        new_func_entries.push((key.clone(), return_type.clone()));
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
        for (key, return_type) in new_func_entries {
            exported_func_return_types.insert(key, return_type);
        }
    }
}

pub(super) fn propagate_signatures<'a>(
    ctx: &CompilationContext,
    native_modules: &'a BTreeMap<PathBuf, perry_hir::Module>,
    exported_func_has_rest: &mut BTreeMap<(String, String), bool>,
    exported_func_param_counts: &mut BTreeMap<(String, String), usize>,
    exported_func_synthetic_arguments: &mut BTreeSet<(String, String)>,
    exported_func_rest_and_arguments: &mut BTreeSet<(String, String)>,
    exported_func_receivers: &mut BTreeMap<(String, String), perry_codegen::ExportReceiver>,
) {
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
    //
    // An explicit `ReExport`/`Named` binding shadows a same-named `export *`,
    // whatever the iteration or entry order, and every flag of a key comes
    // from the one source it resolves to.
    let mut star_keys: BTreeSet<(String, String)> = BTreeSet::new();
    loop {
        // key -> (param count, has_rest, source key, explicit binding)
        let mut new_func_entries: BTreeMap<
            (String, String),
            (usize, bool, (String, String), bool),
        > = BTreeMap::new();
        for (path, hir_module) in native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                match export {
                    perry_hir::Export::ExportAll { source } => {
                        if let Some((resolved_source, _)) =
                            resolve_import_with_context(source, path, &ctx)
                        {
                            let source_path_str = resolved_source.to_string_lossy().to_string();
                            for ((src_path, func_name), &param_count) in
                                exported_func_param_counts.iter()
                            {
                                if src_path == &source_path_str {
                                    let key = (path_str.clone(), func_name.clone());
                                    if !exported_func_param_counts.contains_key(&key) {
                                        let has_rest = exported_func_has_rest
                                            .get(&(src_path.clone(), func_name.clone()))
                                            .copied()
                                            .unwrap_or(false);
                                        new_func_entries.entry(key).or_insert((
                                            param_count,
                                            has_rest,
                                            (src_path.clone(), func_name.clone()),
                                            false,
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
                            for ((src_path, func_name), &param_count) in
                                exported_func_param_counts.iter()
                            {
                                if src_path == &source_path_str && func_name == imported {
                                    let key = (path_str.clone(), exported.clone());
                                    if !exported_func_param_counts.contains_key(&key)
                                        || star_keys.contains(&key)
                                    {
                                        let has_rest = exported_func_has_rest
                                            .get(&(src_path.clone(), func_name.clone()))
                                            .copied()
                                            .unwrap_or(false);
                                        new_func_entries.insert(
                                            key,
                                            (
                                                param_count,
                                                has_rest,
                                                (src_path.clone(), func_name.clone()),
                                                true,
                                            ),
                                        );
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
                                            if !exported_func_param_counts.contains_key(&key)
                                                || star_keys.contains(&key)
                                            {
                                                let has_rest = exported_func_has_rest
                                                    .get(&key_src)
                                                    .copied()
                                                    .unwrap_or(false);
                                                new_func_entries.insert(
                                                    key,
                                                    (param_count, has_rest, key_src.clone(), true),
                                                );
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
        for (key, (param_count, has_rest, src, explicit)) in new_func_entries {
            exported_func_param_counts.insert(key.clone(), param_count);
            if has_rest {
                exported_func_has_rest.insert(key.clone(), true);
            } else {
                exported_func_has_rest.remove(&key);
            }
            match exported_func_receivers.get(&src).copied() {
                Some(receiver) => exported_func_receivers.insert(key.clone(), receiver),
                None => exported_func_receivers.remove(&key),
            };
            for flags in [
                &mut *exported_func_synthetic_arguments,
                &mut *exported_func_rest_and_arguments,
            ] {
                if flags.contains(&src) {
                    flags.insert(key.clone());
                } else {
                    flags.remove(&key);
                }
            }
            if explicit {
                star_keys.remove(&key);
            } else {
                star_keys.insert(key);
            }
        }
    }
}
