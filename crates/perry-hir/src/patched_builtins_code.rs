//! What of a module is code: the scans of [`super`] read nothing else.
//!
//! TypeScript erases a type before the program runs, so a name in one is
//! neither read nor written nor bound. The same holds for an ambient
//! declaration (`declare const Buffer: any`): it says what the host has, and
//! the name stays the global. The operand of `as`, `satisfies`, `!`
//! and `<T>` is code, and so are decorators, computed keys, parameter
//! properties, `extends`, enum bodies and namespaces.

use swc_ecma_ast as ast;

use crate::lower::ambient::declarator_binds_nothing;

/// The parts of `impl Visit` that keep a scan out of what TypeScript erases. A scan with an own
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
        fn visit_decl(&mut self, d: &ast::Decl) {
            match d {
                ast::Decl::Var(v) if v.declare => {
                    for d in &v.decls {
                        if !$crate::lower::ambient::declarator_binds_nothing(v, d) {
                            d.visit_with(self);
                        }
                    }
                }
                _ if $crate::patched_builtins::code::is_erased(d) => {}
                _ => d.visit_children_with(self),
            }
        }
        fn visit_default_decl(&mut self, d: &ast::DefaultDecl) {
            if !matches!(d, ast::DefaultDecl::Fn(f) if f.function.body.is_none()) {
                d.visit_children_with(self);
            }
        }
        fn visit_class_member(&mut self, m: &ast::ClassMember) {
            if !$crate::patched_builtins::code::is_erased_member(m) {
                m.visit_children_with(self);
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

/// The part of `impl Visit` that reads `import B = Buffer` as the `var` the
/// lowering makes of it, for a scan that follows values.
macro_rules! aliases_are_vars {
    () => {
        fn visit_ts_import_equals_decl(&mut self, d: &ast::TsImportEqualsDecl) {
            if let Some(var) = $crate::lower::import_alias_as_var(d) {
                var.visit_with(self);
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

/// Does the declaration make no binding and run no code? The declarators of a
/// `declare const` are asked one by one ([`declarator_binds_nothing`]).
///
/// A namespace that holds only a `const enum` is not erased: an object is made
/// for it. tsc makes none by default, but does under `isolatedModules` and
/// `preserveConstEnums`.
pub(super) fn is_erased(d: &ast::Decl) -> bool {
    match d {
        ast::Decl::Class(c) => c.declare,
        // Without a body: an overload.
        ast::Decl::Fn(f) => f.declare || f.function.body.is_none(),
        ast::Decl::Var(v) => v.declare && v.decls.iter().all(|d| declarator_binds_nothing(v, d)),
        ast::Decl::Using(_) => false,
        ast::Decl::TsInterface(_) | ast::Decl::TsTypeAlias(_) => true,
        ast::Decl::TsEnum(e) => e.declare,
        ast::Decl::TsModule(m) => is_erased_namespace(m),
    }
}

/// Is there no object for this block of a namespace? The scans and the
/// lowering both ask here, so a name is the global for both or for neither.
pub(crate) fn is_erased_namespace(m: &ast::TsModuleDecl) -> bool {
    m.declare || m.global || m.body.as_ref().is_none_or(holds_only_types)
}

/// TypeScript makes no object for a namespace that holds only types. An
/// ambient value in one (`export declare const a: T`) is a value to it.
fn holds_only_types(body: &ast::TsNamespaceBody) -> bool {
    let is_type = |d: &ast::Decl| match d {
        ast::Decl::TsInterface(_) | ast::Decl::TsTypeAlias(_) => true,
        ast::Decl::TsModule(m) => m.body.as_ref().is_some_and(holds_only_types),
        _ => false,
    };
    match body {
        ast::TsNamespaceBody::TsNamespaceDecl(n) => holds_only_types(&n.body),
        ast::TsNamespaceBody::TsModuleBlock(b) => b.body.iter().all(|item| match item {
            ast::ModuleItem::Stmt(ast::Stmt::Decl(d)) => is_type(d),
            ast::ModuleItem::Stmt(_) => false,
            ast::ModuleItem::ModuleDecl(d) => match d {
                ast::ModuleDecl::ExportDecl(e) => is_type(&e.decl),
                // An alias that is not exported is emitted for a use only.
                ast::ModuleDecl::TsImportEquals(i) => !i.is_export,
                ast::ModuleDecl::ExportNamed(e) => e.type_only || e.specifiers.is_empty(),
                _ => false,
            },
        }),
    }
}

/// An overload, an abstract member, or a field that is only declared.
pub(super) fn is_erased_member(m: &ast::ClassMember) -> bool {
    match m {
        ast::ClassMember::Constructor(c) => c.body.is_none(),
        ast::ClassMember::Method(m) => m.function.body.is_none(),
        ast::ClassMember::PrivateMethod(m) => m.function.body.is_none(),
        ast::ClassMember::ClassProp(p) => p.declare || p.is_abstract,
        ast::ClassMember::TsIndexSignature(_) => true,
        _ => false,
    }
}
