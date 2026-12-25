//! Published barrels (notably Remeda) spell re-exports as imports followed by
//! `export { local as public }`. Normalize only modules whose runtime imports
//! are bare imports or named bindings forwarded through local export lists,
//! with an entirely side-effect-free, acyclic static dependency tree.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use swc_ecma_ast as ast;

use super::super::import_helpers::cached_resolve_import_with_lexical_base;
use super::CompilationContext;

pub(crate) fn normalize(
    module: &ast::Module,
    path: &Path,
    ctx: &mut CompilationContext,
) -> Option<ast::Module> {
    if !super::enabled()
        || !module.body.iter().all(|item| {
            matches!(
                item,
                ast::ModuleItem::ModuleDecl(
                    ast::ModuleDecl::Import(_)
                        | ast::ModuleDecl::ExportNamed(_)
                        | ast::ModuleDecl::ExportAll(_)
                ) | ast::ModuleItem::Stmt(ast::Stmt::Empty(_))
            )
        })
    {
        return None;
    }
    // Import aliases/attributes can change resolution or select a file loader.
    // Re-export collection does not share those paths; retain such imports.
    if module.body.iter().any(|item| {
        matches!(item,
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import))
                if import.phase != ast::ImportPhase::Evaluation
                    || import.with.is_some()
                    || ctx.package_aliases.contains_key(import.src.value.to_string_lossy().as_ref())
        )
    }) {
        return None;
    }

    let mut exports: HashMap<String, Vec<ast::NamedExport>> = HashMap::new();
    for item in &module.body {
        let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(export)) = item else {
            continue;
        };
        if export.src.is_some() || export.type_only {
            continue;
        }
        for spec in &export.specifiers {
            let ast::ExportSpecifier::Named(named) = spec else {
                return None;
            };
            if named.is_type_only {
                continue;
            }
            let ast::ModuleExportName::Ident(local) = &named.orig else {
                return None;
            };
            let mut single = export.clone();
            let mut named = named.clone();
            // Renaming orig to the imported name below must not rename the
            // public export when the original list omitted `as public`.
            named.exported = Some(named.exported.clone().unwrap_or_else(|| named.orig.clone()));
            single.specifiers = vec![ast::ExportSpecifier::Named(named)];
            exports
                .entry(local.sym.to_string())
                .or_default()
                .push(single);
        }
    }
    let mut candidates = HashSet::<&str>::new();
    let mut bare = Vec::new();
    let mut sources = Vec::new();
    for item in &module.body {
        let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) = item else {
            continue;
        };
        if import.type_only {
            continue;
        }
        if import.specifiers.is_empty() {
            bare.push(import.src.as_ref());
        } else if import.specifiers.iter().any(|s| !s.is_type_only()) {
            sources.push(import.src.as_ref());
        }
        for spec in &import.specifiers {
            let ast::ImportSpecifier::Named(named) = spec else {
                return None;
            };
            if named.is_type_only {
                continue;
            }
            if !exports.contains_key(named.local.sym.as_ref()) {
                return None;
            }
            candidates.insert(named.local.sym.as_ref());
        }
    }
    if candidates.is_empty() {
        return None;
    }

    let mut state = std::mem::take(&mut ctx.reexport_pruner);
    let safe = state.scan.can_drop_tree(path, ctx);
    ctx.reexport_pruner = state;
    if !safe {
        return None;
    }

    // Bundlers also emit bare imports of chunks reachable through forwarded
    // bindings. In a pure, acyclic tree those chunks can follow demand for
    // the bindings. Independent bare imports stay in place.
    let mut repeated = HashSet::new();
    if !bare.is_empty() {
        let canonical = path.canonicalize().ok()?;
        let resolve = |source: &ast::Str, ctx: &mut CompilationContext| {
            cached_resolve_import_with_lexical_base(
                &source.value.to_string_lossy(),
                path,
                &canonical,
                ctx,
            )
        };
        let mut covered = HashSet::new();
        for source in sources {
            let dep = resolve(source, ctx)?;
            ctx.reexport_pruner
                .scan
                .static_tree(&dep.source_path, &mut covered);
        }
        for source in bare {
            if covered.contains(&resolve(source, ctx)?.canonical_path) {
                repeated.insert(&source.value);
            }
        }
    }

    let mut result = module.clone();
    result.body.clear();
    for item in &module.body {
        match item {
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) if !import.type_only => {
                if import.specifiers.is_empty() {
                    if !repeated.contains(&import.src.value) {
                        result.body.push(item.clone());
                    }
                    continue;
                }
                let mut remaining = import.clone();
                let mut forwarded = Vec::new();
                remaining.specifiers.retain(|spec| {
                    let ast::ImportSpecifier::Named(named) = spec else {
                        return true;
                    };
                    if named.is_type_only {
                        return true;
                    }
                    let imported = named
                        .imported
                        .clone()
                        .unwrap_or_else(|| ast::ModuleExportName::Ident(named.local.clone()));
                    for template in &exports[named.local.sym.as_ref()] {
                        let mut export = template.clone();
                        export.span = import.span;
                        export.src = Some(import.src.clone());
                        export.with = import.with.clone();
                        let ast::ExportSpecifier::Named(spec) = &mut export.specifiers[0] else {
                            unreachable!();
                        };
                        spec.orig = imported.clone();
                        forwarded.push(ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(
                            export,
                        )));
                    }
                    false
                });
                if !remaining.specifiers.is_empty() {
                    result
                        .body
                        .push(ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(
                            remaining,
                        )));
                }
                result.body.extend(forwarded);
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(export))
                if export.src.is_none() && !export.type_only =>
            {
                let mut remaining = export.clone();
                remaining.specifiers.retain(|spec| match spec {
                    ast::ExportSpecifier::Named(named) if !named.is_type_only => {
                        match &named.orig {
                            ast::ModuleExportName::Ident(local) => {
                                !candidates.contains(local.sym.as_ref())
                            }
                            _ => true,
                        }
                    }
                    _ => true,
                });
                if !remaining.specifiers.is_empty() {
                    result
                        .body
                        .push(ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(
                            remaining,
                        )));
                }
            }
            _ => result.body.push(item.clone()),
        }
    }
    Some(result)
}

#[test]
fn only_runtime_bindings_can_cover_a_bare_import() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let path = root.join("index.ts");
    let source = "import './shared'; import './other';
                  import { type T } from './other';
                  import { value } from './middle';
                  export { value };";
    std::fs::write(&path, source).unwrap();
    std::fs::write(root.join("middle.ts"), "export { value } from './shared';").unwrap();
    std::fs::write(root.join("shared.ts"), "export const value = 1;").unwrap();
    std::fs::write(root.join("other.ts"), "export type T = number;").unwrap();
    let module = perry_parser::parse_typescript(source, "index.ts").unwrap();
    let mut ctx = CompilationContext::new(root.to_owned());
    let result = normalize(&module, &path, &mut ctx).unwrap();
    let bare: Vec<_> = result
        .body
        .iter()
        .filter_map(|item| match item {
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(i)) if i.specifiers.is_empty() => {
                Some(i.src.value.to_string_lossy())
            }
            _ => None,
        })
        .collect();
    assert_eq!(bare, ["./other"]);
}
