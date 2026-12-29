//! What `require()` returns for an ES module. Node decides it by the module's
//! exports: the value of an export named `"module.exports"`; else, for a
//! module with a default export and no `__esModule` of its own, a namespace
//! that adds `__esModule`; else the module's namespace.
//!
//! The added name comes from a facade module, as in Node, so its other
//! exports stay live bindings of the target.
use perry_parser::reads::{self, AskPath};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// The import specifier of a facade: this, then the target's path.
const FACADE: &str = "perry:require-esm:";

/// The exported names that decide the result.
#[derive(Default)]
struct Names {
    default: bool,
    es_module: bool,
    module_exports: bool,
}

impl Names {
    fn add(&mut self, name: &str) {
        match name {
            "default" => self.default = true,
            "__esModule" => self.es_module = true,
            "module.exports" => self.module_exports = true,
            _ => {}
        }
    }

    fn add_pat(&mut self, pat: &ast::Pat) {
        struct Bindings<'a>(&'a mut Names);
        impl Visit for Bindings<'_> {
            fn visit_binding_ident(&mut self, id: &ast::BindingIdent) {
                self.0.add(&id.sym);
            }
            fn visit_expr(&mut self, _: &ast::Expr) {}
        }
        pat.visit_with(&mut Bindings(self));
    }

    /// The names `path` exports. A `*` never forwards `default`.
    fn collect(&mut self, path: &Path, visited: &mut Vec<PathBuf>) {
        if visited.iter().any(|v| v == path) {
            return;
        }
        visited.push(path.to_path_buf());
        let Some(module) = reads::read_to_string(path)
            .ok()
            .and_then(|s| perry_parser::parse_typescript(&s, &path.to_string_lossy()).ok())
        else {
            return;
        };
        for item in &module.body {
            let ast::ModuleItem::ModuleDecl(decl) = item else {
                continue;
            };
            match decl {
                ast::ModuleDecl::ExportDefaultExpr(_) => self.default = true,
                ast::ModuleDecl::ExportDefaultDecl(d) => {
                    self.default |= !matches!(d.decl, ast::DefaultDecl::TsInterfaceDecl(_));
                }
                ast::ModuleDecl::ExportDecl(d) => match &d.decl {
                    ast::Decl::Var(v) => v.decls.iter().for_each(|d| self.add_pat(&d.name)),
                    ast::Decl::Fn(f) => self.add(&f.ident.sym),
                    ast::Decl::Class(c) => self.add(&c.ident.sym),
                    ast::Decl::TsEnum(e) if !e.declare => self.add(&e.id.sym),
                    _ => {}
                },
                ast::ModuleDecl::ExportNamed(e) if !e.type_only => {
                    for specifier in &e.specifiers {
                        let name = match specifier {
                            ast::ExportSpecifier::Named(n) if !n.is_type_only => {
                                n.exported.as_ref().unwrap_or(&n.orig)
                            }
                            ast::ExportSpecifier::Namespace(n) => &n.name,
                            _ => continue,
                        };
                        match name {
                            ast::ModuleExportName::Ident(i) => self.add(&i.sym),
                            ast::ModuleExportName::Str(s) => {
                                self.add(s.value.as_str().unwrap_or_default())
                            }
                        }
                    }
                }
                ast::ModuleDecl::ExportAll(e) if !e.type_only => {
                    let source = e.src.value.as_str().unwrap_or_default();
                    if let Some(next) =
                        super::super::resolve::resolve_relative_import_path(source, path)
                    {
                        let default = self.default;
                        self.collect(&next, visited);
                        self.default = default;
                    }
                }
                _ => {}
            }
        }
    }
}

/// The import that binds `local` to what `require()` of the ES module at
/// `target` returns. `source` is the target's specifier as a string literal.
pub(in crate::commands::compile) fn import_statement(
    target: &Path,
    local: &str,
    source: &str,
) -> String {
    let mut names = Names::default();
    names.collect(target, &mut Vec::new());
    if names.module_exports {
        return format!("import {{ \"module.exports\" as {local} }} from {source};");
    }
    if !names.default || names.es_module {
        return format!("import * as {local} from {source};");
    }
    let target = target.ask_canonicalize().unwrap_or(target.to_path_buf());
    let facade = serde_json::to_string(&format!("{FACADE}{}", target.to_string_lossy()))
        .expect("path is JSON encodable");
    format!("import * as {local} from {facade};")
}

/// Is the default export of `target`, an ES module source, what a `require` of
/// the CommonJS file `published` from it returns? It is when that file assigns
/// `module.exports` and does not mark itself `__esModule`, or assigns its own
/// default (`module.exports = exports.default`).
pub(super) fn stands_for_module_exports(target: &Path, published: &Path) -> bool {
    if target == published {
        return false;
    }
    let Ok(source) = reads::read_to_string(published) else {
        return false;
    };
    if !super::detect::is_commonjs_file(&source, published) {
        return false;
    }
    // Blank where `source` has a comment or a string, at the same offsets.
    let code = super::detect::strip_comments_and_strings(&source);
    let assigns = |value: &str| {
        let value = perry_perex::tooling::Regex::new(&format!(r"^\s*{value}"));
        perry_perex::tooling::Regex::new(r"\bmodule\.exports\s*=").is_ok_and(|re| {
            re.find_iter(&code)
                .filter_map(|m| source.get(m.end()..))
                .any(|rest| value.as_ref().is_ok_and(|value| value.is_match(rest)))
        })
    };
    if !assigns(r#"exports(?:\.default|\[["']default["']\])"#)
        && (source.contains("__esModule") || !assigns("[^=\\s]"))
    {
        return false;
    }
    let mut names = Names::default();
    names.collect(target, &mut Vec::new());
    names.default && !names.module_exports
}

/// The target of a facade specifier.
pub(in crate::commands::compile) fn facade_target(specifier: &str) -> Option<&Path> {
    specifier.strip_prefix(FACADE).map(Path::new)
}

/// Write the facade of `target` under the cache directory; its canonical path.
/// One file per target, so every `require()` of it returns the same object.
pub(in crate::commands::compile) fn write_facade(
    cache_dir: &Path,
    target: &Path,
) -> Result<PathBuf> {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    target.hash(&mut hasher);
    let dir = cache_dir.join("synthetic-modules");
    super::super::cache_files::create_dir_all(&dir)
        .with_context(|| format!("create {}", dir.display()))?;
    let dir = dir.ask_canonicalize()?;
    let path = dir.join(format!("require-esm-{:016x}.mjs", hasher.finish()));
    let specifier = super::wrap::relative_import_specifier(&dir, target)
        .unwrap_or_else(|| target.to_string_lossy().into_owned());
    let specifier = serde_json::to_string(&specifier).expect("path is JSON encodable");
    let source = format!(
        "export * from {specifier};\nexport {{ default }} from {specifier};\nexport const __esModule = true;\n"
    );
    super::super::cache_files::write_if_changed(&path, source)
        .with_context(|| format!("write {}", path.display()))?;
    reads::note_written(&path);
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_exports_decide_what_a_require_binds() {
        let dir = tempfile::tempdir().unwrap();
        let binds = |source: &str| {
            let target = dir.path().join("t.mts");
            std::fs::write(&target, source).unwrap();
            import_statement(&target, "m", "'./t.mts'")
        };
        std::fs::write(
            dir.path().join("star.mjs"),
            "export default 1; export const __esModule = true;",
        )
        .unwrap();
        let namespace = "import * as m from './t.mts';";
        for source in [
            "export const a = 1;",
            "export default interface I {}",
            "export type { default } from './star.mjs';",
            "export * from './star.mjs';",
            "export default 1; export * from './star.mjs';",
            "export default 1; export const { __esModule } = { __esModule: 0 };",
            "export default 1; export enum __esModule { value = 7 }",
        ] {
            assert_eq!(binds(source), namespace, "{source}");
        }
        for source in [
            "export default 1;",
            "export default 1; export declare enum __esModule { value = 7 }",
            "export default function f() {}",
            "const a = 1; export { a as default };",
            "export { __esModule as default } from './star.mjs';",
            "export * as default from './star.mjs';",
        ] {
            let import = binds(source);
            assert!(
                import.starts_with(&format!("import * as m from \"{FACADE}")),
                "{source}: {import}"
            );
        }
        assert_eq!(
            binds("const a = 1; export { a as 'module.exports', a as default };"),
            "import { \"module.exports\" as m } from './t.mts';"
        );
    }

    #[test]
    fn the_published_file_decides_whether_a_default_export_is_the_module() {
        let dir = tempfile::tempdir().unwrap();
        let (target, published) = (dir.path().join("i.ts"), dir.path().join("i.js"));
        let default = |source: &str, js: &str| {
            std::fs::write(&target, source).unwrap();
            std::fs::write(&published, js).unwrap();
            stands_for_module_exports(&target, &published)
        };
        let source = "export default function f() {}";
        assert!(default(source, "module.exports = function () {};"));
        assert!(default(source, "module.exports = class {};"));
        let marked = "exports.__esModule = true; exports.default = f;";
        assert!(!default(source, marked));
        for value in ["exports.default", "exports['default']"] {
            let js = format!("{marked} module.exports = {value};");
            assert!(default(source, &js), "{js}");
        }
        assert!(!default(
            source,
            "if (module.exports === x) exports.default = f;"
        ));
        assert!(!default(
            "export const a = 1;",
            "module.exports = { a: 1 };"
        ));
        for js in [
            "// module.exports = f;\nexports.default = f;",
            "/* module.exports = exports.default; */ exports.default = f;",
            "exports.help = 'module.exports = f';",
        ] {
            assert!(!default(source, js), "{js}");
        }
        for js in [
            "// é module.exports =\nmodule.exports = f;",
            "module.exports = 'é';",
        ] {
            assert!(default(source, js), "{js}");
        }
        assert!(!stands_for_module_exports(&published, &published));
        let module = dir.path().join("i.mjs");
        for js in [
            "// module.exports = f;\nexport default function f() {}",
            "const c = (module) => { module.exports = 1; }; export default c;",
        ] {
            std::fs::write(&module, js).unwrap();
            assert!(!stands_for_module_exports(&target, &module), "{js}");
        }
    }

    #[test]
    fn a_facade_reexports_its_target_and_adds_the_mark() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let target = root.join("t.mjs");
        std::fs::write(&target, "export default 1;").unwrap();
        let import = import_statement(&target, "m", "'./t.mjs'");
        let literal = import.split('"').nth(1).unwrap();
        let specifier: String = serde_json::from_str(&format!("\"{literal}\"")).unwrap();
        assert_eq!(facade_target(&specifier), Some(target.as_path()));
        let facade = write_facade(&root.join("cache"), &target).unwrap();
        assert_eq!(
            std::fs::read_to_string(&facade).unwrap(),
            "export * from \"../../t.mjs\";\nexport { default } from \"../../t.mjs\";\nexport const __esModule = true;\n"
        );
        assert_eq!(write_facade(&root.join("cache"), &target).unwrap(), facade);
    }
}
