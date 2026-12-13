//! Import bindings that name one `const` of another module.
//!
//! An import binding is the exporter's binding (ECMA-262 16.2.1.7), so every
//! fact about the exporter's `const` is a fact about the importer's name for
//! it. `collect` gives such a name a local id of the importing module and
//! the exporter's `BindingFacts`; the driver makes each read of the name a
//! read of that local (`perry_hir::imported_globals`), and codegen backs the
//! local with the exporter's own module global.
//!
//! The read has no dead-zone check and the global no owner transfer, so a
//! binding is linked only when neither can be missed:
//!
//! - It is a `const` one top-level statement of its module declares.
//! - Its module finishes evaluating before any importer runs: no path of
//!   module loads leads from it back to itself, and nothing it reaches loads
//!   a module at a time of its own (`import()`, a deferred `require`).
//! - It holds only program objects and the primitives that live in the
//!   value word. A String, BigInt or Symbol is a heap value of one agent
//!   (`perry_codegen` `global_transfer`); a function or class reaches its
//!   callers by its own symbol.
//!
//! Facts about the function that declares a binding, or about every function
//! that can name it, do not cross the import: they are dropped.

use std::collections::{BTreeMap, HashSet};

use perry_hir::{Export, Expr, Import, ImportSpecifier, Module, Stmt};

use crate::bindings::{BindingFacts, ModuleBindings, Rep};
use crate::model::{prim, TokKind, TOP};
use crate::r#gen::Gen;

/// The importer's name `local` is the `const` `origin` of `module`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportedConst {
    pub local: String,
    /// The id the name has in the importing module.
    pub id: u32,
    /// The exporting module's path and the binding's id there.
    pub module: String,
    pub origin: u32,
}

/// Primitives whose value is the word itself.
const IN_WORD: u16 = prim::NUM | prim::BOOL | prim::NULL | prim::UNDEF;

/// Fill `ModuleBindings::imported_consts` (module docs).
pub(crate) fn collect(g: &Gen<'_>, bindings: &mut [ModuleBindings]) {
    if g.m.aborted || g.view.is_some() {
        return;
    }
    let mut settled: BTreeMap<u32, bool> = BTreeMap::new();
    for mi in 0..g.modules.len().min(bindings.len()) {
        let module = g.modules[mi].1;
        let mut next = None;
        for imp in module.imports.iter().filter(|i| loads(i)) {
            for spec in &imp.specifiers {
                let (local, imported) = match spec {
                    ImportSpecifier::Named { imported, local } => (local, imported.as_str()),
                    ImportSpecifier::Default { local } => (local, "default"),
                    ImportSpecifier::Namespace { .. } => continue,
                };
                if module.locally_redeclared_imports.contains(local) {
                    continue;
                }
                let Some(at) = target(g, imp) else { continue };
                let Some((t, origin)) = resolve(g, at, imported, &mut HashSet::new()) else {
                    continue;
                };
                if t as usize == mi || !*settled.entry(t).or_insert_with(|| settles_first(g, t)) {
                    continue;
                }
                let Some(facts) = portable(g, &bindings[t as usize], t, origin) else {
                    continue;
                };
                let id = next.unwrap_or_else(|| {
                    perry_transform::generator::compute_max_local_id(module).saturating_add(1)
                });
                next = Some(id + 1);
                let number = bindings[t as usize]
                    .const_numbers
                    .iter()
                    .find(|(l, _)| *l == origin)
                    .map(|(_, n)| *n);
                let mb = &mut bindings[mi];
                mb.locals.push((id, facts));
                mb.const_numbers.extend(number.map(|n| (id, n)));
                mb.imported_consts.push(ImportedConst {
                    local: local.clone(),
                    id,
                    module: g.modules[t as usize].0.to_string(),
                    origin,
                });
            }
        }
    }
}

/// The import evaluates its module.
fn loads(imp: &Import) -> bool {
    !imp.type_only && !imp.runtime_erased
}

fn target(g: &Gen<'_>, imp: &Import) -> Option<u32> {
    g.path_index.get(imp.resolved_path.as_ref()?).copied()
}

fn source(g: &Gen<'_>, mi: u32, source: &str) -> Option<u32> {
    let (path, module) = g.modules[mi as usize];
    match g.export_sources.get(path).and_then(|m| m.get(source)) {
        Some(p) => g.path_index.get(p).copied(),
        None => target(g, module.imports.iter().find(|i| i.source == source)?),
    }
}

/// The `const` that `export name` of module `mi` is (ResolveExport,
/// ECMA-262 16.2.1.7.2.2). `None` for anything else it may be.
fn resolve(
    g: &Gen<'_>,
    mi: u32,
    name: &str,
    seen: &mut HashSet<(u32, String)>,
) -> Option<(u32, u32)> {
    if !seen.insert((mi, name.to_string())) {
        return None;
    }
    let module = g.modules[mi as usize].1;
    if module.is_commonjs_wrap()
        || module.exported_functions.iter().any(|(n, _)| n == name)
        || module
            .functions
            .iter()
            .any(|f| f.is_exported && f.name == name)
    {
        return None;
    }
    let mut stars = Vec::new();
    for e in &module.exports {
        match e {
            Export::Named { local, exported } if exported == name => {
                if let Some(id) = declared(module, local) {
                    let stored = |n: &String| module.exported_objects.contains(n);
                    return (stored(local) || stored(exported)).then_some((mi, id));
                }
                let (imp, imported) = module.imports.iter().filter(|i| loads(i)).find_map(|i| {
                    i.specifiers.iter().find_map(|s| match s {
                        ImportSpecifier::Named { imported, local: l } if l == local => {
                            Some((i, imported.as_str()))
                        }
                        ImportSpecifier::Default { local: l } if l == local => Some((i, "default")),
                        _ => None,
                    })
                })?;
                return resolve(g, target(g, imp)?, imported, seen);
            }
            Export::ReExport {
                source: s,
                imported,
                exported,
            } if exported == name => return resolve(g, source(g, mi, s)?, imported, seen),
            Export::NamespaceReExport { name: n, .. } if n == name => return None,
            Export::ExportAll { source } => stars.push(source),
            _ => {}
        }
    }
    // `default` is no name an `export *` forwards, and one that two sources
    // may supply is ambiguous.
    match stars.as_slice() {
        [only] if name != "default" => resolve(g, source(g, mi, only)?, name, seen),
        _ => None,
    }
}

/// The id of the one `const name` among the module's top-level statements.
fn declared(module: &Module, name: &str) -> Option<u32> {
    let mut lets = module.init.iter().filter_map(|s| match s {
        Stmt::Let {
            id,
            name: n,
            mutable,
            ..
        } if n == name => Some((*id, *mutable)),
        _ => None,
    });
    match (lets.next(), lets.next()) {
        (Some((id, false)), None) => Some(id),
        _ => None,
    }
}

/// Module `t` has finished evaluating when any module that imports it runs.
fn settles_first(g: &Gen<'_>, t: u32) -> bool {
    let mut seen = HashSet::new();
    let mut todo = vec![t];
    while let Some(mi) = todo.pop() {
        let module = g.modules[mi as usize].1;
        let mut own_time = module
            .imports
            .iter()
            .any(|i| loads(i) && (i.is_dynamic || i.is_deferred || i.is_deferred_require));
        perry_hir::tdz_check::for_each_module_expr(module, &mut |e| {
            own_time |= matches!(e, Expr::DynamicImport { .. });
        });
        if own_time {
            return false;
        }
        let imports = module
            .imports
            .iter()
            .filter(|i| loads(i))
            .filter_map(|i| target(g, i));
        let exports = module.exports.iter().filter_map(|e| match e {
            Export::ReExport { source: s, .. }
            | Export::ExportAll { source: s }
            | Export::NamespaceReExport { source: s, .. } => source(g, mi, s),
            Export::Named { .. } => None,
        });
        for next in imports.chain(exports) {
            if next == t {
                return false;
            }
            if seen.insert(next) {
                todo.push(next);
            }
        }
    }
    true
}

/// `e` parses a JSON text that is an object or array, as a large literal is
/// lowered (`perry_hir` `lower_expr::json_literal`): its value is no
/// primitive, which the one node of a parse does not say.
fn is_json_tree(e: &Expr) -> bool {
    let (Expr::JsonParse(text) | Expr::JsonParseTyped { text, .. }) = e else {
        return false;
    };
    matches!(text.as_ref(), Expr::String(s) if s.starts_with(['[', '{']))
}

/// The facts of binding `origin` of module `t` that hold under another
/// module's name for it; `None` when the binding cannot be linked.
fn portable(g: &Gen<'_>, mb: &ModuleBindings, t: u32, origin: u32) -> Option<BindingFacts> {
    let node = &g.m.nodes[*g.mods[t as usize].locals.get(&origin)? as usize];
    let objects = node.pts.to_sorted();
    let text_tree = g.modules[t as usize].1.init.iter().any(
        |s| matches!(s, Stmt::Let { id, init: Some(e), .. } if *id == origin && is_json_tree(e)),
    );
    let prims = if text_tree { 0 } else { node.prim };
    if prims & !IN_WORD != 0
        || (objects.is_empty() && prims == 0)
        || objects
            .iter()
            .any(|&v| v == TOP || !matches!(g.m.toks[v as usize], TokKind::Obj(..)))
        || mb.record_array_locals.iter().any(|(l, _)| *l == origin)
    {
        return None;
    }
    let (_, facts) = mb.locals.iter().find(|(l, _)| *l == origin)?;
    if matches!(facts.rep, Rep::Record(_)) {
        return None;
    }
    Some(BindingFacts {
        bodies: Vec::new(),
        class_object: None,
        stable_length: false,
        stable_front: false,
        named_length: false,
        generator_source: false,
        ..facts.clone()
    })
}
