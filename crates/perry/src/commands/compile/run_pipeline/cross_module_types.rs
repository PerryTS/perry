//! Cross-module HIR fix-ups that run before the HIR is frozen: enum
//! re-export propagation, imported enum references and imported type aliases.

use super::*;

/// An enum by module and name, and its members.
type EnumEntry = ((String, String), Vec<(String, perry_hir::EnumValue)>);

pub(super) fn propagate_enum_reexports(
    ctx: &CompilationContext,
    exported_enums: &mut BTreeMap<(String, String), Vec<(String, perry_hir::EnumValue)>>,
) {
    loop {
        let mut new_enum_entries: Vec<EnumEntry> = Vec::new();
        for (path, hir_module) in &ctx.native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                let source_str = match export {
                    perry_hir::Export::ExportAll { source } => Some((source.as_str(), None)),
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => Some((
                        source.as_str(),
                        Some((imported.as_str(), exported.as_str())),
                    )),
                    _ => None,
                };
                if let Some((source, re_export_names)) = source_str
                    && let Some((resolved_source, _)) =
                        resolve_import_with_context(source, path, ctx)
                {
                    let source_path_str = resolved_source.to_string_lossy().to_string();
                    for ((src_path, enum_name), members) in exported_enums.iter() {
                        if src_path == &source_path_str {
                            let (propagate, exported_name) = match re_export_names {
                                Some((imported, exported)) => {
                                    (enum_name == imported, exported.to_string())
                                }
                                None => (true, enum_name.clone()),
                            };
                            if propagate {
                                let key = (path_str.clone(), exported_name);
                                if !exported_enums.contains_key(&key) {
                                    new_enum_entries.push((key, members.clone()));
                                }
                            }
                        }
                    }
                }
            }
        }
        if new_enum_entries.is_empty() {
            break;
        }
        for (key, members) in new_enum_entries {
            exported_enums.insert(key, members);
        }
    }
}

pub(super) fn fix_imported_enums(
    ctx: &mut CompilationContext,
    exported_enums: &BTreeMap<(String, String), Vec<(String, perry_hir::EnumValue)>>,
) {
    let mut module_enums: BTreeMap<PathBuf, BTreeMap<String, Vec<(String, perry_hir::EnumValue)>>> =
        BTreeMap::new();
    // #10421: the import bindings of each module bound to another module's
    // exported symbol const.
    let mut module_symbols: BTreeMap<PathBuf, std::collections::BTreeSet<String>> = BTreeMap::new();
    for (path, hir_module) in &ctx.native_modules {
        let mut imported_enums_for_module: BTreeMap<String, Vec<(String, perry_hir::EnumValue)>> =
            BTreeMap::new();
        for import in &hir_module.imports {
            if import.module_kind != perry_hir::ModuleKind::NativeCompiled {
                continue;
            }
            let resolved_path = match &import.resolved_path {
                Some(p) => p.clone(),
                None => continue,
            };
            for spec in &import.specifiers {
                let (local_name, exported_name) = match spec {
                    perry_hir::ImportSpecifier::Named { imported, local } => {
                        (local.clone(), imported.clone())
                    }
                    perry_hir::ImportSpecifier::Default { local } => (local.clone(), local.clone()),
                    perry_hir::ImportSpecifier::Namespace { .. } => continue,
                };
                if matches!(spec, perry_hir::ImportSpecifier::Named { .. })
                    && perry_hir::eval_classifier::is_symbol_export(&resolved_path, &exported_name)
                {
                    module_symbols
                        .entry(path.clone())
                        .or_default()
                        .insert(local_name.clone());
                }
                let key = (resolved_path.clone(), exported_name.clone());
                if let Some(members) = exported_enums.get(&key) {
                    imported_enums_for_module.insert(local_name, members.clone());
                }
            }
        }
        if !imported_enums_for_module.is_empty() {
            module_enums.insert(path.clone(), imported_enums_for_module);
        }
    }
    ctx.module_pool
        .edit(&mut ctx.native_modules, |path, module| {
            if let Some(imported_enums) = module_enums.get(path) {
                perry_hir::fix_imported_enums(module, imported_enums);
            }
        });
    // #10421: an `E.Function` read reaches the `Function` constructor
    // unless `E` is an enum, and `globalThis[k]` unless `k` is a symbol; the
    // pre-scan deferred the imported ones.
    perry_hir::eval_classifier::resolve_deferred_import_bindings(
        |path, local| {
            module_enums
                .get(std::path::Path::new(path))
                .is_some_and(|enums| enums.contains_key(local))
        },
        |path, local| {
            module_symbols
                .get(std::path::Path::new(path))
                .is_some_and(|symbols| symbols.contains(local))
        },
    );
}

pub(super) fn resolve_imported_type_aliases(ctx: &mut CompilationContext) {
    let mut exported_aliases: BTreeMap<(String, String), perry_hir::AliasDef> = BTreeMap::new();
    for (path, hir_module) in &ctx.native_modules {
        let path_str = path.to_string_lossy().to_string();
        for alias in &hir_module.type_aliases {
            if alias.is_exported {
                exported_aliases.insert(
                    (path_str.clone(), alias.name.clone()),
                    perry_hir::AliasDef {
                        params: alias.type_params.clone(),
                        ty: alias.ty.clone(),
                    },
                );
            }
        }
    }
    loop {
        let mut new_entries: Vec<((String, String), perry_hir::AliasDef)> = Vec::new();
        for (path, hir_module) in &ctx.native_modules {
            let path_str = path.to_string_lossy().to_string();
            for export in &hir_module.exports {
                let re_export = match export {
                    perry_hir::Export::ExportAll { source } => Some((source.as_str(), None)),
                    perry_hir::Export::ReExport {
                        source,
                        imported,
                        exported,
                    } => Some((
                        source.as_str(),
                        Some((imported.as_str(), exported.as_str())),
                    )),
                    _ => None,
                };
                let Some((source, names)) = re_export else {
                    continue;
                };
                let Some((resolved_source, _)) = resolve_import_with_context(source, path, ctx)
                else {
                    continue;
                };
                let source_path_str = resolved_source.to_string_lossy().to_string();
                for ((src_path, alias_name), def) in &exported_aliases {
                    if src_path != &source_path_str {
                        continue;
                    }
                    let (propagate, exported_name) = match names {
                        Some((imported, exported)) => {
                            (alias_name == imported, exported.to_string())
                        }
                        None => (true, alias_name.clone()),
                    };
                    if propagate {
                        let key = (path_str.clone(), exported_name);
                        if !exported_aliases.contains_key(&key)
                            && !new_entries.iter().any(|(k, _)| k == &key)
                        {
                            new_entries.push((key, def.clone()));
                        }
                    }
                }
            }
        }
        if new_entries.is_empty() {
            break;
        }
        for (key, def) in new_entries {
            exported_aliases.insert(key, def);
        }
    }

    // Per-module scope tables: own declarations plus imported bindings.
    let mut tables: BTreeMap<PathBuf, perry_hir::AliasTable> = BTreeMap::new();
    for (path, hir_module) in &ctx.native_modules {
        let mut table = perry_hir::AliasTable::new();
        for alias in &hir_module.type_aliases {
            table.insert(
                alias.name.clone(),
                perry_hir::AliasDef {
                    params: alias.type_params.clone(),
                    ty: alias.ty.clone(),
                },
            );
        }
        for import in &hir_module.imports {
            if import.module_kind != perry_hir::ModuleKind::NativeCompiled {
                continue;
            }
            let Some(resolved_path) = &import.resolved_path else {
                continue;
            };
            for spec in &import.specifiers {
                let (local_name, exported_name) = match spec {
                    perry_hir::ImportSpecifier::Named { imported, local } => {
                        (local.clone(), imported.clone())
                    }
                    perry_hir::ImportSpecifier::Default { local } => (local.clone(), local.clone()),
                    perry_hir::ImportSpecifier::Namespace { .. } => continue,
                };
                if let Some(def) = exported_aliases.get(&(resolved_path.clone(), exported_name)) {
                    table.entry(local_name).or_insert_with(|| def.clone());
                }
            }
        }
        if !table.is_empty() {
            tables.insert(path.clone(), table);
        }
    }

    // Close alias bodies in their defining scope (`ComponentId<T>` spells
    // `EntityId<T, "component">`, which spells `number`), then refresh the
    // imported copies. Chains are short; the bound only guards a cycle.
    for _ in 0..8 {
        let mut changed = false;
        let mut closed: BTreeMap<(String, String), perry_hir::AliasDef> = BTreeMap::new();
        for (path, hir_module) in &ctx.native_modules {
            let Some(table) = tables.get(path) else {
                continue;
            };
            let path_str = path.to_string_lossy().to_string();
            for alias in &hir_module.type_aliases {
                let Some(def) = table.get(&alias.name) else {
                    continue;
                };
                let resolved = perry_hir::type_alias_resolve::resolve_type(&def.ty, table);
                if resolved != def.ty {
                    changed = true;
                }
                closed.insert(
                    (path_str.clone(), alias.name.clone()),
                    perry_hir::AliasDef {
                        params: def.params.clone(),
                        ty: resolved,
                    },
                );
            }
        }
        if !changed {
            break;
        }
        for (key, def) in &closed {
            if let Some(existing) = exported_aliases.get_mut(key) {
                *existing = def.clone();
            }
        }
        // Re-exported copies share the defining alias's body.
        let mut by_body: Vec<((String, String), perry_hir::AliasDef)> = Vec::new();
        for (key, def) in &exported_aliases {
            for (ckey, cdef) in &closed {
                if ckey != key && def.params == cdef.params && def.ty == cdef.ty {
                    by_body.push((key.clone(), cdef.clone()));
                }
            }
        }
        for (key, def) in by_body {
            exported_aliases.insert(key, def);
        }
        for (path, hir_module) in &ctx.native_modules {
            let Some(table) = tables.get_mut(path) else {
                continue;
            };
            let path_str = path.to_string_lossy().to_string();
            for alias in &hir_module.type_aliases {
                if let Some(def) = closed.get(&(path_str.clone(), alias.name.clone())) {
                    table.insert(alias.name.clone(), def.clone());
                }
            }
            for import in &hir_module.imports {
                if import.module_kind != perry_hir::ModuleKind::NativeCompiled {
                    continue;
                }
                let Some(resolved_path) = &import.resolved_path else {
                    continue;
                };
                for spec in &import.specifiers {
                    let (local_name, exported_name) = match spec {
                        perry_hir::ImportSpecifier::Named { imported, local } => {
                            (local.clone(), imported.clone())
                        }
                        perry_hir::ImportSpecifier::Default { local } => {
                            (local.clone(), local.clone())
                        }
                        perry_hir::ImportSpecifier::Namespace { .. } => continue,
                    };
                    if let Some(def) = exported_aliases.get(&(resolved_path.clone(), exported_name))
                    {
                        table.insert(local_name, def.clone());
                    }
                }
            }
        }
    }

    ctx.module_pool
        .edit(&mut ctx.native_modules, |path, module| {
            if let Some(table) = tables.get(path) {
                perry_hir::resolve_type_aliases_in_module(module, table);
            }
        });
}
