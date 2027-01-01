//! Resolve namespace entries to the module that owns each exported binding.

use super::ExportBindings;
use crate::ir::{Export, ImportSpecifier, Module, Stmt};
use std::collections::HashSet;

/// #6304: where an exported name's value actually lives, after following
/// import bindings and re-export hops through the module graph.
pub(super) struct BindingOrigin {
    /// Module that owns the binding.
    pub(super) source_module: String,
    /// The name the binding has *in* `source_module`.
    pub(super) source_local: String,
    /// `Some(m)` when the binding is the module namespace of `m` rather than
    /// a plain value (`import * as X` / `export * as X`).
    pub(super) namespace_of: Option<String>,
    pub(super) namespace_deferred: bool,
    /// The name is only a type: TypeScript erases every export of it.
    pub(super) type_only: bool,
}

impl BindingOrigin {
    fn type_in(module: &str, name: &str) -> Self {
        Self {
            source_module: module.to_string(),
            source_local: name.to_string(),
            namespace_of: None,
            namespace_deferred: false,
            type_only: true,
        }
    }
}

/// True when `module` actually defines `name`, as opposed to importing or
/// re-exporting it. A definition stops origin resolution.
pub(super) fn defines_local_binding(module: &Module, name: &str) -> bool {
    local_definitions(module).any(|defined| defined == name)
}

/// The names `module` defines.
pub fn local_definitions(module: &Module) -> impl Iterator<Item = &str> {
    let functions = module.functions.iter().map(|f| f.name.as_str());
    let classes = module.classes.iter().map(|c| c.name.as_str());
    let globals = module.globals.iter().map(|g| g.name.as_str());
    let enums = module.enums.iter().map(|e| e.name.as_str());
    // Module-scoped `const` / `let` declarations live as direct `Stmt::Let`
    // entries in `Module::init`, not in `Module::globals`. They are still
    // real local definitions and must stop a re-export origin walk.
    let init = module.init.iter().filter_map(|stmt| match stmt {
        Stmt::Let { name, .. } => Some(name.as_str()),
        _ => None,
    });
    functions
        .chain(classes)
        .chain(globals)
        .chain(enums)
        .chain(init)
}

/// True when `module` exports its own binding `name` under that same name.
/// Only such a binding answers an export-name lookup: a private `function foo`
/// is not the export `foo`, which may instead arrive through `export *`.
fn exports_own_binding(module: &impl ExportBindings, name: &str) -> bool {
    module.exports().iter().any(|export| {
        matches!(export, Export::Named { local, exported } if local == name && exported == name)
    })
}

/// The import binding, if any, that `name` refers to in `module`.
/// Native imports are excluded because their source has no compiled HIR owner.
fn find_import_binding(
    module: &impl ExportBindings,
    name: &str,
) -> Option<(String, ImportBindingKind)> {
    for import in module.imports() {
        if import.type_only || import.runtime_erased || import.is_native {
            continue;
        }
        for spec in &import.specifiers {
            match spec {
                ImportSpecifier::Named { imported, local } if local == name => {
                    return Some((
                        import.source.clone(),
                        ImportBindingKind::Value(imported.clone()),
                    ));
                }
                ImportSpecifier::Default { local } if local == name => {
                    return Some((
                        import.source.clone(),
                        ImportBindingKind::Value("default".to_string()),
                    ));
                }
                ImportSpecifier::Namespace { local } if local == name => {
                    return Some((
                        import.source.clone(),
                        ImportBindingKind::Namespace(import.is_deferred),
                    ));
                }
                _ => {}
            }
        }
    }
    None
}

enum ImportBindingKind {
    Value(String),
    Namespace(bool),
}

/// Resolve `(module_name, local)` to the module that actually defines the
/// binding. Returns `None` when the chain does not move or leaves the compiled
/// module graph, preserving the caller's existing one-hop fallback.
/// `as_export` says `start_local` is an export name of `start_module` rather
/// than a binding in its scope.
pub(super) fn resolve_binding_origin<'a, F, M>(
    start_module: &str,
    start_local: &str,
    as_export: bool,
    lookup: &F,
) -> Option<BindingOrigin>
where
    F: Fn(&str) -> Option<&'a M>,
    M: ExportBindings + 'a,
{
    let mut seen = HashSet::new();
    let origin = resolve_exported_binding(start_module, start_local, as_export, lookup, &mut seen)?;
    (origin.source_module != start_module
        || origin.source_local != start_local
        || origin.namespace_of.is_some()
        || origin.type_only)
        .then_some(origin)
}

/// Resolve one exported binding to its owner, including an `export *` barrel.
///
/// #7964: `leaf: export const v`, `barrel: export * from leaf`, and
/// `bridge: export { v } from barrel` must resolve to `leaf`, because the pure
/// barrel does not emit a `perry_fn_barrel__v` getter. Each star branch gets its
/// own cycle set; distinct successful owners are ambiguous and do not resolve.
///
/// `as_export` marks `local` as an export name (import, re-export, and star
/// hops). A same-named binding then only resolves when the module exports it,
/// so a private `foo` in one star source cannot shadow or conflict with the
/// exported `foo` of another.
fn resolve_exported_binding<'a, F, M>(
    module_name: &str,
    local: &str,
    as_export: bool,
    lookup: &F,
    seen: &mut HashSet<(String, String)>,
) -> Option<BindingOrigin>
where
    F: Fn(&str) -> Option<&'a M>,
    M: ExportBindings + 'a,
{
    if !seen.insert((module_name.to_string(), local.to_string())) {
        return None;
    }
    let module = lookup(module_name)?;
    let own_binding = !as_export || exports_own_binding(module, local);

    if own_binding && module.defines_local_binding(local) {
        return Some(BindingOrigin {
            source_module: module_name.to_string(),
            source_local: local.to_string(),
            namespace_of: None,
            namespace_deferred: false,
            type_only: false,
        });
    }
    let import = if own_binding {
        find_import_binding(module, local)
    } else {
        None
    };
    if let Some((source, kind)) = import
        && lookup(&source).is_some()
    {
        return match kind {
            ImportBindingKind::Value(imported) => {
                resolve_exported_binding(&source, &imported, true, lookup, seen)
            }
            ImportBindingKind::Namespace(deferred) => Some(BindingOrigin {
                source_module: source.clone(),
                source_local: String::new(),
                namespace_of: Some(source),
                namespace_deferred: deferred,
                type_only: false,
            }),
        };
    }

    if own_binding && module.is_type_only_binding(local) {
        return Some(BindingOrigin::type_in(module_name, local));
    }

    // `const _null = ...; export { _null as null }` maps the export name back
    // to the local binding before the walk continues. Zod exports both `null`
    // and `undefined` this way.
    for export in module.exports() {
        if let Export::Named {
            local: source,
            exported,
        } = export
            && exported == local
            && source != local
        {
            return resolve_exported_binding(module_name, source, false, lookup, seen);
        }
    }

    // Explicit cross-module exports take precedence over star exports.
    for export in module.exports() {
        match export {
            Export::ReExport {
                source,
                imported,
                exported,
            } if exported == local && lookup(source).is_some() => {
                return resolve_exported_binding(source, imported, true, lookup, seen);
            }
            Export::NamespaceReExport { source, name }
                if name == local && lookup(source).is_some() =>
            {
                return Some(BindingOrigin {
                    source_module: source.clone(),
                    source_local: String::new(),
                    namespace_of: Some(source.clone()),
                    namespace_deferred: false,
                    type_only: false,
                });
            }
            _ => {}
        }
    }

    let own_type = || {
        (as_export && module.exports_erased_type(local))
            .then(|| BindingOrigin::type_in(module_name, local))
    };
    if local == "default" {
        return own_type();
    }

    let mut found_type: Option<BindingOrigin> = None;
    let mut resolved: Option<BindingOrigin> = None;
    for export in module.exports() {
        let Export::ExportAll { source } = export else {
            continue;
        };
        let mut branch_seen = seen.clone();
        let Some(candidate) =
            resolve_exported_binding(source, local, true, lookup, &mut branch_seen)
        else {
            continue;
        };
        if candidate.type_only {
            found_type = Some(candidate);
            continue;
        }
        if resolved.as_ref().is_some_and(|prior| {
            prior.source_module != candidate.source_module
                || prior.source_local != candidate.source_local
                || prior.namespace_of != candidate.namespace_of
                || prior.namespace_deferred != candidate.namespace_deferred
        }) {
            return None;
        }
        resolved = Some(candidate);
    }
    resolved.or(found_type).or_else(own_type)
}
