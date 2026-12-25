//! Tells the async and generator transforms which imports their modules assign
//! again: such an import is read before an argument that suspends, and any
//! other one keeps its direct call.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use perry_hir::{Export, ImportSpecifier, Module, ModuleKind};
use perry_transform::ImportedName;

use super::super::cjs_wrap::support::SPECIFIER;
use super::super::resolve::cached_resolve_import;
use super::super::CompilationContext;

/// The assigned exports of a module. `None` for a CommonJS module, and for one
/// that is not finished yet, on an import cycle: any export may be assigned.
type Assigned = Option<HashSet<String>>;

fn assigned_by(ctx: &CompilationContext, path: PathBuf) -> Assigned {
    let known = ctx.assigned_exports.get(&path).cloned();
    known.or_else(|| {
        let canonical = path.canonicalize().ok()?;
        ctx.assigned_exports.get(&canonical).cloned()
    })?
}

/// Hand the transforms the imports of `module`, and record its own exports for
/// the modules that import it, which finish later.
pub(super) fn settle(ctx: &mut CompilationContext, path: &Path, module: &Module) {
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
            let assigned = has(&assigned, name);
            imported.insert(local.clone(), ImportedName::Binding { assigned });
        }
    }

    // An export of a CommonJS module is a property of `module.exports`, which
    // any code can store to.
    let commonjs = module.imports.iter().any(|i| i.source == SPECIFIER);
    let mut exports = (!commonjs).then(|| perry_transform::assigned_exports(module));
    for export in &module.exports {
        let source = match export {
            Export::ReExport { source, .. } | Export::ExportAll { source } => {
                match cached_resolve_import(source, path, ctx) {
                    Some((_, ModuleKind::NativeRust)) | None => Some(HashSet::new()),
                    Some((source, _)) => assigned_by(ctx, source),
                }
            }
            Export::Named { .. } | Export::NamespaceReExport { .. } => None,
        };
        let Some(names) = &mut exports else { break };
        match export {
            Export::Named { local, exported } => {
                if imported.get(local) == Some(&ImportedName::Binding { assigned: true }) {
                    names.insert(exported.clone());
                }
            }
            Export::ReExport {
                imported, exported, ..
            } => {
                if has(&source, imported) {
                    names.insert(exported.clone());
                }
            }
            Export::ExportAll { .. } => match source {
                Some(source) => names.extend(source.into_iter().filter(|n| n != "default")),
                None => exports = None,
            },
            Export::NamespaceReExport { .. } => {}
        }
    }
    ctx.assigned_exports.insert(path.to_path_buf(), exports);
    perry_transform::set_imported_names(imported);
}
