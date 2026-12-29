//! Native ESM namespaces are ordinary compiled modules. Their exports use the
//! existing native import bindings, including the canonical CommonJS default,
//! and their namespace object uses the ordinary module layout and live getters.
//! No runtime loader, namespace registry, or extra identity cache is involved.
//!
//! `perry/updater` is such a module too. Part of it is the TypeScript in
//! `updater.ts`: the names that no native function provides are imported from
//! the generated module, and the native ones keep their direct calls.

use perry_parser::reads;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

const UPDATER: &str = "perry/updater";

pub(super) fn is_builtin(specifier: &str) -> bool {
    specifier == UPDATER
        || !perry_hir::is_bare_prefix_only_builtin(specifier)
            && perry_hir::is_node_builtin_module(
                specifier.strip_prefix("node:").unwrap_or(specifier),
            )
}

/// Whether the public export `name` of `module` is written in TypeScript. A name
/// the manifest lacks is not: lowering reports it.
fn in_typescript(module: &str, name: &str) -> bool {
    module == UPDATER
        && perry_api_manifest::module_has_public_named_export(module, name)
        && !perry_dispatch::PERRY_UPDATER_TABLE
            .iter()
            .any(|row| row.method == name)
}

/// `updater.ts` and the native functions, which have no function value of their
/// own, as functions that call them.
fn updater_source() -> String {
    let mut source = String::from(include_str!("updater.ts"));
    for row in perry_dispatch::PERRY_UPDATER_TABLE {
        let name = row.method;
        let args = (0..row.args.len())
            .map(|index| format!("a{index}"))
            .collect::<Vec<_>>();
        let params = args.iter().map(|arg| format!("{arg}?: any"));
        let params = params.collect::<Vec<_>>().join(", ");
        writeln!(
            source,
            "import {{ {name} as native_{name} }} from \"{UPDATER}\";\n\
             function call_{name}({params}): any {{ return native_{name}({}); }}\n\
             export {{ call_{name} as {name} }};",
            args.join(", ")
        )
        .unwrap();
    }
    source
}

/// One source module per canonical builtin in this compilation's generated
/// source directory. Both static namespaces and dynamic imports resolve here,
/// so the ordinary module init guard owns their identity and GC roots.
pub(super) fn materialize(cache_dir: &Path, specifier: &str) -> Result<PathBuf> {
    let module = specifier.strip_prefix("node:").unwrap_or(specifier);
    let filename = module
        .as_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let path = cache_dir
        .join("synthetic-modules")
        // This compiler-owned bridge is TypeScript source even when its generated
        // directory sits under node_modules; it must never enter runtime JS.
        .join(format!("native-esm-{filename}.ts"));
    let source = source(module);
    if std::fs::read(&path).ok().as_deref() != Some(source.as_bytes()) {
        // Concurrent compiles share this directory: tolerate an existing one
        // and rename a complete file into place.
        crate::commands::compile::cache_files::create_dir_all(path.parent().unwrap())
            .with_context(|| format!("create native namespace directory for {}", path.display()))?;
        crate::commands::compile::cache_files::write_if_changed(&path, source)
            .with_context(|| format!("write native namespace {}", path.display()))?;
    }
    reads::note_written(&path);
    Ok(path)
}

/// The public manifest already defines which bindings a static native named
/// import may expose. Forward those exact bindings, rather than copying the
/// mutable CommonJS object's properties or inventing a second export table.
fn named_exports(module: &str) -> BTreeSet<&'static str> {
    perry_api_manifest::entries_for_module(module)
        .filter(|entry| perry_api_manifest::module_has_public_named_export(module, entry.name))
        .map(|entry| entry.name)
        .filter(|name| *name != "default")
        .collect()
}

fn source(module: &str) -> String {
    if module == UPDATER {
        return updater_source();
    }
    let names = named_exports(module);
    let specifier = serde_json::to_string(&format!("node:{module}")).unwrap();
    let mut source =
        format!("import __perry_default from {specifier};\nexport default __perry_default;\n");
    if !names.is_empty() {
        let names = names.into_iter().collect::<Vec<_>>().join(", ");
        writeln!(source, "import {{ {names} }} from {specifier};").unwrap();
        writeln!(source, "export {{ {names} }};").unwrap();
    }
    source
}

/// Direct reads of public native exports already have the ordinary ESM
/// binding lowering (including snapshot cells). Keep that lowering when the
/// namespace object itself is unobservable. Computed reads, default/prototype
/// reads, writes, and whole-value uses need the actual ESM namespace shape.
struct NamespaceUse<'a> {
    local: &'a str,
    source: &'a str,
    observes_object: bool,
    writing: bool,
}

impl Visit for NamespaceUse<'_> {
    fn visit_import_decl(&mut self, _: &ast::ImportDecl) {}
    fn visit_binding_ident(&mut self, _: &ast::BindingIdent) {}
    // A type (`crypto.Hash`, `typeof fs`) is erased: it observes nothing.
    fn visit_ts_type(&mut self, _: &ast::TsType) {}
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.observes_object |= ident.sym.as_ref() == self.local;
    }
    fn visit_member_expr(&mut self, member: &ast::MemberExpr) {
        if matches!(member.obj.as_ref(), ast::Expr::Ident(id) if id.sym.as_ref() == self.local) {
            let direct_export = matches!(&member.prop, ast::MemberProp::Ident(name)
                if name.sym.as_ref() != "default"
                    && !in_typescript(self.source, name.sym.as_ref())
                    && perry_api_manifest::module_has_public_named_export(self.source, name.sym.as_ref()));
            self.observes_object |= self.writing || !direct_export;
        } else {
            member.obj.visit_with(self);
        }
        if let ast::MemberProp::Computed(property) = &member.prop {
            property.expr.visit_with(self);
        }
    }
    fn visit_prop_name(&mut self, name: &ast::PropName) {
        if let ast::PropName::Computed(computed) = name {
            computed.expr.visit_with(self);
        }
    }
    fn visit_assign_expr(&mut self, assignment: &ast::AssignExpr) {
        let writing = self.writing;
        self.writing = true;
        assignment.left.visit_with(self);
        self.writing = writing;
        assignment.right.visit_with(self);
    }
    fn visit_update_expr(&mut self, update: &ast::UpdateExpr) {
        let writing = self.writing;
        self.writing = true;
        update.arg.visit_with(self);
        self.writing = writing;
    }
    fn visit_unary_expr(&mut self, unary: &ast::UnaryExpr) {
        let writing = self.writing;
        self.writing |= unary.op == ast::UnaryOp::Delete;
        unary.arg.visit_with(self);
        self.writing = writing;
    }
}

fn observes_namespace(module: &ast::Module, import: &ast::ImportDecl) -> bool {
    let source = import.src.value.as_str().unwrap_or("");
    import.specifiers.iter().any(|specifier| {
        let ast::ImportSpecifier::Namespace(namespace) = specifier else {
            return false;
        };
        let mut usage = NamespaceUse {
            local: namespace.local.sym.as_ref(),
            source,
            observes_object: false,
            writing: false,
        };
        module.visit_with(&mut usage);
        usage.observes_object
    })
}

fn export_name(name: &ast::ModuleExportName) -> &str {
    match name {
        ast::ModuleExportName::Ident(ident) => ident.sym.as_ref(),
        ast::ModuleExportName::Str(string) => string.value.as_str().unwrap_or(""),
    }
}

/// The specifiers of an `import` that read the generated module.
fn reads_generated(source: &str, specifier: &ast::ImportSpecifier) -> bool {
    match specifier {
        ast::ImportSpecifier::Namespace(_) => true,
        ast::ImportSpecifier::Named(named) => {
            let imported = named.imported.as_ref();
            !named.is_type_only
                && in_typescript(
                    source,
                    imported.map_or(named.local.sym.as_ref(), export_name),
                )
        }
        ast::ImportSpecifier::Default(_) => false,
    }
}

/// The specifiers of an `export .. from` that read the generated module.
fn forwards_generated(source: &str, specifier: &ast::ExportSpecifier) -> bool {
    match specifier {
        ast::ExportSpecifier::Namespace(_) => source == UPDATER,
        ast::ExportSpecifier::Named(named) => {
            !named.is_type_only && in_typescript(source, export_name(&named.orig))
        }
        ast::ExportSpecifier::Default(_) => false,
    }
}

/// A native namespace import denotes the ESM namespace, while a default or
/// named import keeps its existing native binding. Split mixed declarations
/// (`import value, * as ns from 'fs'`) so each takes its ordinary path.
///
/// `export * from 'fs'` forwards the names of that same namespace module: a
/// native module has no export list of its own for the star to resolve.
pub(super) fn rewrite_static(
    module: &ast::Module,
    cache_dir: &Path,
) -> Result<Option<ast::Module>> {
    let mut replacement = None;
    for (index, item) in module.body.iter().enumerate() {
        if let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportAll(export)) = item {
            let source = export.src.value.as_str().unwrap_or("");
            if export.type_only || !is_builtin(source) {
                continue;
            }
            let path = materialize(cache_dir, source)?;
            let rewritten = replacement.get_or_insert_with(|| module.clone());
            let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportAll(target)) =
                &mut rewritten.body[index]
            else {
                unreachable!()
            };
            target.src.value = path.to_string_lossy().as_ref().into();
            target.src.raw = None;
            continue;
        }
        if let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(export)) = item {
            let source = export.src.as_ref().and_then(|src| src.value.as_str());
            let Some(source) = source.filter(|_| !export.type_only) else {
                continue;
            };
            let (moved, kept): (Vec<_>, Vec<_>) = export
                .specifiers
                .iter()
                .cloned()
                .partition(|specifier| forwards_generated(source, specifier));
            if moved.is_empty() {
                continue;
            }
            let path = materialize(cache_dir, source)?;
            let rewritten = replacement.get_or_insert_with(|| module.clone());
            let mut target = export.clone();
            target.specifiers = moved;
            target.src = Some(Box::new(path.to_string_lossy().as_ref().into()));
            let target = ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(target));
            if kept.is_empty() {
                rewritten.body[index] = target;
            } else {
                let mut native = export.clone();
                native.specifiers = kept;
                rewritten.body[index] =
                    ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(native));
                rewritten.body.push(target);
            }
            continue;
        }
        let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) = item else {
            continue;
        };
        let source = import.src.value.as_str().unwrap_or("");
        if import.type_only || !is_builtin(source) {
            continue;
        }
        let observed = observes_namespace(module, import);
        let moves = |specifier: &ast::ImportSpecifier| {
            reads_generated(source, specifier)
                && (observed || !matches!(specifier, ast::ImportSpecifier::Namespace(_)))
        };
        if !import.specifiers.iter().any(moves) {
            continue;
        }
        let path = materialize(cache_dir, source)?;
        let rewritten = replacement.get_or_insert_with(|| module.clone());
        let ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(target)) =
            &mut rewritten.body[index]
        else {
            unreachable!()
        };
        let mut generated = target.clone();
        generated.specifiers.retain(moves);
        generated.src.value = path.to_string_lossy().as_ref().into();
        generated.src.raw = None;
        target.specifiers.retain(|specifier| !moves(specifier));
        if target.specifiers.is_empty() {
            *target = generated;
        } else {
            // Append the additional hoisted import without changing any of the
            // original declaration's specifiers or attributes.
            rewritten
                .body
                .push(ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(
                    generated,
                )));
        }
    }
    Ok(replacement)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_public_members_keep_native_esm_lowering() {
        let directory = tempfile::tempdir().unwrap();
        let ast = perry_parser::parse_typescript(
            "import * as fs from 'fs'; console.log(typeof fs.readFileSync);",
            "native.ts",
        )
        .unwrap();
        assert!(rewrite_static(&ast, directory.path()).unwrap().is_none());
        assert!(!directory.path().join("synthetic-modules").exists());
    }

    #[test]
    fn type_references_do_not_observe_the_namespace() {
        for text in [
            "import * as crypto from 'crypto'; function f(): crypto.Hash { return crypto.createHash('sha1'); }",
            "import * as fs from 'fs'; let x: typeof fs.readFileSync = fs.readFileSync;",
            "import * as fs from 'fs'; const y = fs.readFileSync as unknown as Array<fs.Stats>;",
        ] {
            let directory = tempfile::tempdir().unwrap();
            let ast = perry_parser::parse_typescript(text, "native.ts").unwrap();
            assert!(
                rewrite_static(&ast, directory.path()).unwrap().is_none(),
                "{text}"
            );
        }
    }

    #[test]
    fn namespace_object_observations_use_the_ordinary_namespace() {
        for expression in [
            "fs",
            "fs.default",
            "fs['readFileSync']",
            "fs.missing",
            "fs.readFileSync = 1",
            "delete fs.readFileSync",
        ] {
            let directory = tempfile::tempdir().unwrap();
            let text = format!("import * as fs from 'fs'; {expression};");
            let ast = perry_parser::parse_typescript(&text, "native.ts").unwrap();
            assert!(
                rewrite_static(&ast, directory.path()).unwrap().is_some(),
                "{expression}"
            );
        }
    }

    #[test]
    fn a_star_export_forwards_the_generated_module() {
        let sources = |text: &str| {
            let directory = tempfile::tempdir().unwrap();
            let ast = perry_parser::parse_typescript(text, "native.ts").unwrap();
            let rewritten = rewrite_static(&ast, directory.path()).unwrap()?;
            let sources = rewritten.body.iter().filter_map(|item| match item {
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportAll(export)) => {
                    Some(export.src.value.to_string_lossy().into_owned())
                }
                _ => None,
            });
            Some(sources.collect::<Vec<_>>())
        };
        let stars = sources("export * from 'fs'; export * from './a'; export * from 'node:fs';");
        let stars = stars.unwrap();
        assert!(stars[0].contains("synthetic-modules"), "{stars:?}");
        assert_eq!(stars[1], "./a");
        assert_eq!(stars[0], stars[2]);
        assert!(sources("export type * from 'fs'; export * from './a';").is_none());
    }

    /// The namespace forwards the manifest's public names, so every export the
    /// runtime implements for a Node builtin submodule must be one of them;
    /// otherwise `ns.<export>` reads undefined (node:trace_events once had no
    /// manifest surface and `traceEvents.createTracing` was not a function).
    #[test]
    fn namespace_forwards_every_runtime_submodule_export() {
        for (module, _, exports) in perry_dispatch::native_submodule_exports::SUBMODULE_EXPORTS {
            if !is_builtin(module) {
                continue;
            }
            let names = named_exports(module);
            for (name, _) in exports.iter().filter(|(name, _)| *name != "default") {
                assert!(
                    names.contains(name),
                    "node:{module} implements {name} but its ESM namespace does not forward it"
                );
            }
        }
    }

    /// The exports of these modules have no declared value, so their keys are
    /// all the declaration states: exactly the names the namespace forwards.
    #[test]
    fn undescribed_exports_are_declared_exactly_as_forwarded() {
        for module in ["punycode", "sqlite"] {
            let name = format!("node:{module}");
            assert!(is_builtin(&name));
            let declared: BTreeSet<&str> = perry_codegen::realm_manifest::REALM
                .iter()
                .find(|e| e.name == name)
                .unwrap_or_else(|| panic!("{name} is not declared"))
                .own
                .iter()
                .filter(|p| !p.symbol)
                .map(|p| p.key)
                .collect();
            let mut forwarded = named_exports(module);
            forwarded.insert("default");
            assert_eq!(declared, forwarded, "{name}");
        }
    }

    /// The sources of `text` after the rewrite, `updater` for the generated module.
    fn updater_sources(text: &str) -> Vec<String> {
        let directory = tempfile::tempdir().unwrap();
        let ast = perry_parser::parse_typescript(text, "native.ts").unwrap();
        let ast = rewrite_static(&ast, directory.path())
            .unwrap()
            .unwrap_or(ast);
        let sources = ast.body.iter().filter_map(|item| match item {
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(d)) => Some(&d.src),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportAll(d)) => Some(&d.src),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(d)) => d.src.as_ref(),
            _ => None,
        });
        sources
            .map(|src| src.value.to_string_lossy().into_owned())
            .map(|src| match src.contains("synthetic-modules") {
                true => "generated".to_string(),
                false => src,
            })
            .collect()
    }

    #[test]
    fn only_the_typescript_names_of_the_updater_read_the_generated_module() {
        let native = "perry/updater";
        for (text, sources) in [
            (
                "import { compareVersions } from 'perry/updater';",
                vec![native],
            ),
            (
                "import { checkForUpdate as c } from 'perry/updater';",
                vec!["generated"],
            ),
            (
                "import { relaunch, initUpdater } from 'perry/updater';",
                vec![native, "generated"],
            ),
            (
                "import { type Update, checkForUpdate } from 'perry/updater';",
                vec![native, "generated"],
            ),
            ("import type { Update } from 'perry/updater';", vec![native]),
            (
                "import * as u from 'perry/updater'; u.compareVersions('1.0.0', '1.0.1');",
                vec![native],
            ),
            (
                "import * as u from 'perry/updater'; u.checkForUpdate({});",
                vec!["generated"],
            ),
            (
                "export { markHealthy, relaunch } from 'perry/updater';",
                vec![native, "generated"],
            ),
            ("export * from 'perry/updater';", vec!["generated"]),
            ("export * as u from 'perry/updater';", vec!["generated"]),
        ] {
            assert_eq!(updater_sources(text), sources, "{text}");
        }
    }

    #[test]
    fn the_updater_source_exports_every_public_name() {
        let source = updater_source();
        for name in named_exports(UPDATER) {
            let exported = match in_typescript(UPDATER, name) {
                true => format!("function {name}("),
                false => format!("as {name} }};"),
            };
            assert!(source.contains(&exported), "{name}");
        }
        perry_parser::parse_typescript(&source, "updater.ts").unwrap();
    }

    #[test]
    fn the_updater_keeps_the_sentinel_of_a_newer_install() {
        let tests = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/src/commands/compile/collect_modules/updater.test.mjs"
        );
        let run = std::process::Command::new("node")
            .args(["--test", tests])
            .output();
        let result = match run {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipped {tests}: node is not on PATH");
                return;
            }
            result => result.expect("running the updater tests"),
        };
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stdout)
        );
    }

    #[test]
    fn canonical_builtin_names_and_prefix_only_rule() {
        assert!(is_builtin("fs"));
        assert!(is_builtin("node:fs"));
        assert!(is_builtin("fs/promises"));
        assert!(is_builtin("node:test"));
        assert!(!is_builtin("test"));
        assert!(!is_builtin("fs/unknown"));
    }

    #[test]
    fn namespace_forwards_native_bindings_without_copying_commonjs() {
        let source = source("fs");
        assert!(source.contains("import __perry_default from \"node:fs\";"));
        assert!(source.contains("export default __perry_default;"));
        assert!(source.contains("readFileSync"));
        assert!(!source.contains("require("));
        assert!(!source.contains("Object.assign"));
    }

    #[test]
    fn static_namespaces_share_one_generated_module_and_keep_default_bindings() {
        let dir = tempfile::tempdir().unwrap();
        let ast = perry_parser::parse_typescript(
            "import fs, * as ns from 'fs'; import * as other from 'node:fs'; console.log(ns, other);",
            "native.ts",
        )
        .unwrap();
        let rewritten = rewrite_static(&ast, dir.path()).unwrap().unwrap();
        let imports: Vec<_> = rewritten
            .body
            .iter()
            .filter_map(|item| match item {
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) => Some(import),
                _ => None,
            })
            .collect();
        assert_eq!(imports.len(), 3);
        assert_eq!(imports[0].src.value.as_str(), Some("fs"));
        assert!(matches!(
            imports[0].specifiers[0],
            ast::ImportSpecifier::Default(_)
        ));
        assert_eq!(imports[1].src.value, imports[2].src.value);
        assert_eq!(
            std::fs::read_dir(dir.path().join("synthetic-modules"))
                .unwrap()
                .count(),
            1
        );
    }
}
