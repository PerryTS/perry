//! What of a module is code: the scans of [`super`] read nothing else.
//!
//! TypeScript erases a type before the program runs, so a name in one is
//! neither read nor written nor bound. The operand of `as`, `satisfies`, `!`
//! and `<T>` is code, and so are decorators, computed keys, parameter
//! properties, `extends`, enum bodies and namespaces.

use swc_ecma_ast as ast;

/// The parts of `impl Visit` that keep a scan out of types. A scan with an own
/// method for imports asks [`is_type_import`] there.
macro_rules! only_code {
    () => {
        fn visit_ts_type(&mut self, _: &ast::TsType) {}
        fn visit_ts_type_ann(&mut self, _: &ast::TsTypeAnn) {}
        fn visit_ts_type_param_decl(&mut self, _: &ast::TsTypeParamDecl) {}
        fn visit_ts_type_param_instantiation(&mut self, _: &ast::TsTypeParamInstantiation) {}
        fn visit_ts_interface_decl(&mut self, _: &ast::TsInterfaceDecl) {}
        fn visit_ts_type_alias_decl(&mut self, _: &ast::TsTypeAliasDecl) {}
        /// `implements I`; the class a class `extends` is an expression.
        fn visit_ts_expr_with_type_args(&mut self, _: &ast::TsExprWithTypeArgs) {}
        fn visit_ts_index_signature(&mut self, _: &ast::TsIndexSignature) {}
        fn visit_module_decl(&mut self, d: &ast::ModuleDecl) {
            if !$crate::patched_builtins::code::is_type_only(d) {
                d.visit_children_with(self);
            }
        }
        fn visit_import_specifiers(&mut self, specifiers: &[ast::ImportSpecifier]) {
            for s in specifiers {
                if !$crate::patched_builtins::code::is_type_import(s) {
                    s.visit_with(self);
                }
            }
        }
        fn visit_export_specifiers(&mut self, specifiers: &[ast::ExportSpecifier]) {
            for s in specifiers {
                if !matches!(s, ast::ExportSpecifier::Named(n) if n.is_type_only) {
                    s.visit_with(self);
                }
            }
        }
    };
}

/// `import type ..`, `export type { .. }`, `import type X = ..`.
pub(super) fn is_type_only(d: &ast::ModuleDecl) -> bool {
    match d {
        ast::ModuleDecl::Import(i) => i.type_only,
        ast::ModuleDecl::ExportNamed(e) => e.type_only,
        ast::ModuleDecl::TsImportEquals(i) => i.is_type_only,
        _ => false,
    }
}

/// `type A` in `import { type A, b }`.
pub(super) fn is_type_import(s: &ast::ImportSpecifier) -> bool {
    matches!(s, ast::ImportSpecifier::Named(n) if n.is_type_only)
}

/// `this` in `function f(this: T, a)`: a type for `this`, no parameter.
pub(super) fn is_this_param(p: &ast::Param) -> bool {
    matches!(&p.pat, ast::Pat::Ident(b) if b.id.sym == "this")
}
