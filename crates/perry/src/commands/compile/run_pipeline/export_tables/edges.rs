//! What re-export propagation reads of the modules: their export rows, each
//! with the module it leads to. The passes over the tables get these rows and
//! the tables, not the modules, so the two together are all their result
//! rests on.

use super::super::*;
use super::Tables;

/// All that [`super::Tables::propagate`] reads.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Declared {
    /// Every module of the program in program order, also those that export
    /// nothing: the tables name classes by the position of their module.
    pub(super) modules: Vec<ModuleEdges>,
    /// The tables before any re-export.
    pub(super) tables: Tables,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct ModuleEdges {
    pub(super) path: String,
    pub(super) exports: Vec<Edge>,
    /// The export no `export *` of this module carries: the record binding
    /// of a wrapped CommonJS module.
    pub(super) unstarred: Option<String>,
}

/// One export row. A `target` is the path the row's source resolves to;
/// `None` where it resolves to nothing.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Edge {
    /// `export * from ".."`
    Star { target: Option<String> },
    /// `export { imported as exported } from ".."`
    From {
        target: Option<String>,
        imported: String,
        exported: String,
    },
    /// `export { local as exported }`
    Named {
        exported: String,
        /// The local names a type only.
        type_only: bool,
        /// The imports that bind the local.
        imports: Vec<(Option<String>, String)>,
    },
    /// `export * as name from ".."`
    Namespace { name: String },
}

impl Edge {
    /// Where the row takes a single binding from: the module and its name
    /// there. A star takes many, and is not among them.
    pub(super) fn sources(&self) -> impl Iterator<Item = (&String, &String)> {
        let (from, imports) = match self {
            Edge::From {
                target, imported, ..
            } => (target.as_ref().map(|target| (target, imported)), &[][..]),
            Edge::Named { imports, .. } => (None, &imports[..]),
            Edge::Star { .. } | Edge::Namespace { .. } => (None, &[][..]),
        };
        let imports = imports
            .iter()
            .filter_map(|(target, imported)| Some((target.as_ref()?, imported)));
        from.into_iter().chain(imports)
    }
}

/// The export rows of all modules. `resolve` answers which module a source
/// named in a module leads to.
pub(super) fn of_program(
    native_modules: &perry_hir::ModuleMap,
    resolve: impl Fn(&str, &Path) -> Option<PathBuf>,
) -> Vec<ModuleEdges> {
    native_modules
        .iter()
        .map(|(path, module)| {
            let target = |source: &str| {
                resolve(source, path).map(|target| target.to_string_lossy().into_owned())
            };
            ModuleEdges {
                path: path.to_string_lossy().into_owned(),
                exports: of_module(module, target),
                unstarred: module.exports.iter().find_map(|export| match export {
                    perry_hir::Export::Named { exported, .. }
                        if module.is_cjs_record_export(exported) =>
                    {
                        Some(exported.clone())
                    }
                    _ => None,
                }),
            }
        })
        .collect()
}

fn of_module(module: &perry_hir::Module, target: impl Fn(&str) -> Option<String>) -> Vec<Edge> {
    let imported = imported_locals(module);
    module
        .exports
        .iter()
        .map(|export| match export {
            perry_hir::Export::ExportAll { source } => Edge::Star {
                target: target(source),
            },
            perry_hir::Export::ReExport {
                source,
                imported,
                exported,
            } => Edge::From {
                target: target(source),
                imported: imported.clone(),
                exported: exported.clone(),
            },
            perry_hir::Export::Named { local, exported } => Edge::Named {
                exported: exported.clone(),
                type_only: module.is_type_only_export_binding(local),
                imports: imported
                    .get(local.as_str())
                    .into_iter()
                    .flatten()
                    .map(|(source, name)| (target(source), (*name).to_owned()))
                    .collect(),
            },
            perry_hir::Export::NamespaceReExport { name, .. } => {
                Edge::Namespace { name: name.clone() }
            }
        })
        .collect()
}

/// The source and the imported name of every import that binds a local, in
/// import order.
fn imported_locals(module: &perry_hir::Module) -> HashMap<&str, Vec<(&str, &str)>> {
    let mut locals: HashMap<&str, Vec<(&str, &str)>> = HashMap::new();
    let named = |export: &perry_hir::Export| matches!(export, perry_hir::Export::Named { .. });
    if !module.exports.iter().any(named) {
        return locals;
    }
    for import in &module.imports {
        for specifier in &import.specifiers {
            let (local, imported) = match specifier {
                perry_hir::ImportSpecifier::Named { local, imported } => (local, imported.as_str()),
                perry_hir::ImportSpecifier::Default { local } => (local, "default"),
                perry_hir::ImportSpecifier::Namespace { .. } => continue,
            };
            locals
                .entry(local)
                .or_default()
                .push((&import.source, imported));
        }
    }
    locals
}
