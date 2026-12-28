//! Names that a module has as types and as no value. TypeScript drops an
//! `export default` of one, as it drops the declaration of the type.

use std::collections::HashSet;

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::lower_expr::is_known_global_identifier_name;
use crate::patched_builtins::code::is_erased_namespace;

/// The names of interfaces, type aliases and type imports of `module` that name
/// no value of it as well. An imported type with the name of a global is left
/// out: tsc drops its default export, other compilers export the global.
///
/// The second set has the names that are only namespaces of types.
pub(super) fn find(module: &ast::Module) -> (HashSet<String>, HashSet<String>) {
    let mut names = Names::default();
    for item in &module.body {
        match item {
            ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) => names.declaration(decl),
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => {
                names.declaration(&export.decl)
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDefaultDecl(export)) => {
                let name = match &export.decl {
                    ast::DefaultDecl::Class(class) => class.ident.as_ref(),
                    ast::DefaultDecl::Fn(function) => function.ident.as_ref(),
                    ast::DefaultDecl::TsInterfaceDecl(_) => None,
                };
                names.values.extend(name.map(|name| name.sym.to_string()));
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::Import(import)) => {
                for specifier in &import.specifiers {
                    let is_type = import.type_only
                        || matches!(specifier, ast::ImportSpecifier::Named(named) if named.is_type_only);
                    let name = specifier.local();
                    if !is_type || !is_known_global_identifier_name(&name.sym) {
                        names.add(name, is_type);
                    }
                }
            }
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::TsImportEquals(import)) => {
                names.add(&import.id, import.is_type_only)
            }
            // A `var` of a nested block is a name of the module.
            ast::ModuleItem::Stmt(stmt) => stmt.visit_with(&mut names),
            _ => {}
        }
    }
    let Names {
        mut types,
        mut namespaces,
        values,
    } = names;
    types.retain(|name| !values.contains(name));
    namespaces.retain(|name| !values.contains(name) && !types.contains(name));
    (types, namespaces)
}

#[derive(Default)]
struct Names {
    types: HashSet<String>,
    namespaces: HashSet<String>,
    values: HashSet<String>,
}

impl Names {
    fn add(&mut self, name: &ast::Ident, is_type: bool) {
        let names = match is_type {
            true => &mut self.types,
            false => &mut self.values,
        };
        names.insert(name.sym.to_string());
    }

    fn declaration(&mut self, decl: &ast::Decl) {
        match decl {
            ast::Decl::TsInterface(it) => self.add(&it.id, true),
            ast::Decl::TsTypeAlias(it) => self.add(&it.id, true),
            ast::Decl::Class(it) => self.add(&it.ident, false),
            ast::Decl::Fn(it) => self.add(&it.ident, false),
            ast::Decl::TsEnum(it) => self.add(&it.id, false),
            ast::Decl::TsModule(it) => {
                if let ast::TsModuleName::Ident(name) = &it.id {
                    // An ambient one describes a value of the host.
                    if !it.declare && is_erased_namespace(it) {
                        self.namespaces.insert(name.sym.to_string());
                    } else {
                        self.add(name, false);
                    }
                }
            }
            ast::Decl::Var(_) | ast::Decl::Using(_) => decl.visit_with(self),
        }
    }
}

impl Visit for Names {
    fn visit_binding_ident(&mut self, name: &ast::BindingIdent) {
        self.add(&name.id, false);
    }

    fn visit_assign_pat_prop(&mut self, prop: &ast::AssignPatProp) {
        self.add(&prop.key.id, false);
    }

    fn visit_function(&mut self, _: &ast::Function) {}

    fn visit_class(&mut self, _: &ast::Class) {}

    fn visit_expr(&mut self, _: &ast::Expr) {}
}

#[cfg(test)]
mod tests {
    fn find(source: &str) -> Vec<String> {
        let module = perry_parser::parse_typescript(source, "names.ts").expect("parses");
        sorted(super::find(&module).0)
    }

    fn sorted(names: std::collections::HashSet<String>) -> Vec<String> {
        let mut names: Vec<String> = names.into_iter().collect();
        names.sort();
        names
    }

    #[test]
    fn a_namespace_of_types_is_its_own_kind_of_type_only_name() {
        let source = "namespace A { export type T = 1; } namespace B.C { interface I {} }
            namespace D { type T = 1; } namespace D { export const a = 1; }
            namespace E { type T = 1; } function E() {} interface F {} namespace F { type T = 1; }
            declare namespace G { const a: number; } namespace H { export declare const a: number; }
            namespace J {}";
        let module = perry_parser::parse_typescript(source, "names.ts").expect("parses");
        let (types, namespaces) = super::find(&module);
        assert_eq!(sorted(types), ["F"]);
        assert_eq!(sorted(namespaces), ["A", "B", "J"]);
    }

    #[test]
    fn a_name_with_a_value_is_no_type_only_name() {
        let found = find(
            "type T = 1; interface I {} export type U = 2; import type V from 'v';
            import W, { type X, Y } from 'w'; interface C {} class C {} type f = 1; function f() {}
            interface B {} const { a: B } = o; interface D {} { var [D = 1] = o; } type E = 1; enum E {}
            interface N {} namespace N { export const n = 1; } type W = 1; interface G {}
            export default class G {} type P = (p: number) => void; const q = (r) => { type S = 1; };",
        );
        assert_eq!(found, ["I", "P", "T", "U", "V", "X"]);
    }

    #[test]
    fn an_imported_type_leaves_a_global_its_name() {
        let found = find(
            "interface Error {} type Map = 1; import type { Date } from 'd'; import type Own from 'o';",
        );
        assert_eq!(found, ["Error", "Map", "Own"]);
    }
}
