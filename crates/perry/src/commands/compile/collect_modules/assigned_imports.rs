//! Tells the async and generator transforms which imports their modules assign
//! again: such an import is read before an argument that suspends, and any
//! other one keeps its direct call.

use perry_parser::reads::AskPath;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use perry_hir::{Export, ImportSpecifier, Module, ModuleKind};
use perry_transform::ImportedName;

use super::super::cjs_wrap::support::SPECIFIER;
use super::ModuleWalk;

/// The assigned exports of a module. `None` for a CommonJS module, and for one
/// that is not finished yet, on an import cycle: any export may be assigned.
pub(crate) type Assigned = Option<HashSet<String>>;

fn assigned_by(ctx: &ModuleWalk<'_>, path: PathBuf) -> Assigned {
    let known = ctx.view.assigned_exports(&path).cloned();
    known.or_else(|| {
        let canonical = path.ask_other_name()?;
        ctx.view.assigned_exports(&canonical).cloned()
    })?
}

/// Add the assigned exports of a namespace exported as `name`, the way
/// [`ImportedName::Namespace`] writes them.
fn add_namespace(names: &mut HashSet<String>, name: &str, inner: &Assigned) {
    match inner {
        Some(inner) => names.extend(inner.iter().map(|export| format!("{name}.{export}"))),
        None => {
            names.insert(format!("{name}.*"));
        }
    }
}

/// The assigned exports of the namespace that is the export `name`, if it is
/// one that has any.
fn namespace_export(assigned: &Assigned, name: &str) -> Option<Assigned> {
    let below = |export: &String| {
        let export = export.strip_prefix(name)?.strip_prefix('.')?;
        Some(export.to_string())
    };
    let names: HashSet<String> = assigned.as_ref()?.iter().filter_map(below).collect();
    (!names.is_empty()).then(|| (!names.contains("*")).then_some(names))
}

/// Hand the transforms the imports of `module`, and record its own exports for
/// the modules that import it, which finish later.
pub(super) fn settle(ctx: &mut ModuleWalk<'_>, path: &Path, module: &Module) {
    let has = |assigned: &Assigned, name: &str| assigned.as_ref().is_none_or(|a| a.contains(name));
    let mut imported = HashMap::new();
    for import in &module.imports {
        if import.is_native || import.module_kind != ModuleKind::NativeCompiled {
            continue;
        }
        let assigned = import
            .resolved_path
            .as_ref()
            .and_then(|path| assigned_by(ctx, path.into()));
        for specifier in &import.specifiers {
            let (local, name) = match specifier {
                ImportSpecifier::Named { imported, local } => (local, imported.as_str()),
                ImportSpecifier::Default { local } => (local, "default"),
                ImportSpecifier::Namespace { local } => {
                    let assigned = assigned.clone();
                    imported.insert(local.clone(), ImportedName::Namespace { assigned });
                    continue;
                }
            };
            let is = match namespace_export(&assigned, name) {
                Some(assigned) => ImportedName::Namespace { assigned },
                None => ImportedName::Binding {
                    assigned: has(&assigned, name),
                },
            };
            imported.insert(local.clone(), is);
        }
    }

    // An export of a CommonJS module is a property of `module.exports`, which
    // any code can store to.
    let commonjs = module.imports.iter().any(|i| i.source == SPECIFIER);
    let mut exports = (!commonjs).then(|| perry_transform::assigned_exports(module));
    for export in &module.exports {
        let source = match export {
            Export::ReExport { source, .. }
            | Export::ExportAll { source }
            | Export::NamespaceReExport { source, .. } => match ctx.resolve_import(source, path) {
                Some((_, ModuleKind::NativeRust)) | None => Some(HashSet::new()),
                Some((source, _)) => assigned_by(ctx, source),
            },
            Export::Named { .. } => None,
        };
        let Some(names) = &mut exports else { break };
        match export {
            Export::Named { local, exported } => match imported.get(local) {
                Some(ImportedName::Binding { assigned: true }) => {
                    names.insert(exported.clone());
                }
                Some(ImportedName::Namespace { assigned }) => {
                    add_namespace(names, exported, assigned)
                }
                _ => {}
            },
            Export::ReExport {
                imported, exported, ..
            } => {
                if let Some(inner) = namespace_export(&source, imported) {
                    add_namespace(names, exported, &inner);
                } else if has(&source, imported) {
                    names.insert(exported.clone());
                }
            }
            Export::ExportAll { .. } => match source {
                Some(source) => names.extend(source.into_iter().filter(|n| n != "default")),
                None => exports = None,
            },
            Export::NamespaceReExport { name, .. } => add_namespace(names, name, &source),
        }
    }
    ctx.out.assigned_exports = Some((path.to_path_buf(), exports));
    perry_transform::set_imported_names(imported);
}
