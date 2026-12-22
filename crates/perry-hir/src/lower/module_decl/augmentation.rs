//! Module augmentation: `declare module "./m" { interface X {} }` in a
//! module adds `X` to the exports of `./m` for the type checker. It emits no
//! code; lowering records the names so the compile driver's import-to-export
//! check finds them (`TypeAugmentation`).

use crate::ir::{Module, TypeAugmentation};
use crate::lower_patterns::collect_binding_names;
use swc_ecma_ast as ast;

/// Record every top-level `declare module "source" { ... }` of `ast_module`
/// with the names its body declares. Every declaration in an ambient module
/// body is exported, with or without `export`.
pub(crate) fn record_type_augmentations(ast_module: &ast::Module, module: &mut Module) {
    for item in &ast_module.body {
        let decl = match item {
            ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) => decl,
            ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => &export.decl,
            _ => continue,
        };
        let ast::Decl::TsModule(ts_module) = decl else {
            continue;
        };
        let (ast::TsModuleName::Str(source), Some(ast::TsNamespaceBody::TsModuleBlock(block))) =
            (&ts_module.id, &ts_module.body)
        else {
            continue;
        };
        let mut names = Vec::new();
        for item in &block.body {
            match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(decl)) => declared_names(decl, &mut names),
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportDecl(export)) => {
                    declared_names(&export.decl, &mut names)
                }
                ast::ModuleItem::ModuleDecl(ast::ModuleDecl::ExportNamed(named)) => {
                    for spec in &named.specifiers {
                        let exported = match spec {
                            ast::ExportSpecifier::Named(named) => {
                                named.exported.as_ref().unwrap_or(&named.orig)
                            }
                            ast::ExportSpecifier::Namespace(ns) => &ns.name,
                            ast::ExportSpecifier::Default(default) => {
                                names.push(default.exported.sym.to_string());
                                continue;
                            }
                        };
                        names.push(match exported {
                            ast::ModuleExportName::Ident(id) => id.sym.to_string(),
                            ast::ModuleExportName::Str(s) => {
                                s.value.as_str().unwrap_or("").to_string()
                            }
                        });
                    }
                }
                ast::ModuleItem::ModuleDecl(
                    ast::ModuleDecl::ExportDefaultDecl(_) | ast::ModuleDecl::ExportDefaultExpr(_),
                ) => names.push("default".to_owned()),
                _ => {}
            }
        }
        module.type_augmentations.push(TypeAugmentation {
            source: source.value.as_str().unwrap_or("").to_string(),
            names,
        });
    }
}

fn declared_names(decl: &ast::Decl, names: &mut Vec<String>) {
    match decl {
        ast::Decl::Class(class) => names.push(class.ident.sym.to_string()),
        ast::Decl::Fn(function) => names.push(function.ident.sym.to_string()),
        ast::Decl::Var(var) => {
            for declarator in &var.decls {
                collect_binding_names(&declarator.name, names);
            }
        }
        ast::Decl::Using(using) => {
            for declarator in &using.decls {
                collect_binding_names(&declarator.name, names);
            }
        }
        ast::Decl::TsInterface(interface) => names.push(interface.id.sym.to_string()),
        ast::Decl::TsTypeAlias(alias) => names.push(alias.id.sym.to_string()),
        ast::Decl::TsEnum(enum_decl) => names.push(enum_decl.id.sym.to_string()),
        ast::Decl::TsModule(ts_module) => {
            if let ast::TsModuleName::Ident(id) = &ts_module.id {
                names.push(id.sym.to_string());
            }
        }
    }
}
