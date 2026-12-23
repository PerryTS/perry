//! Pre-scan for every `class X { … }` DECLARATION name in the module, at any
//! nesting depth.
//!
//! #8882: `lower_new`'s unresolved-constructor guard (#8643) decides at
//! lowering time whether `new X()` can bind at all. Its lookups only see
//! bindings registered so far, but a class declared inside a function body
//! that is lowered LATER is still a legitimate late-bound target — JS
//! resolves the constructor reference when the `new` executes, not when the
//! enclosing method is compiled. The CJS wrap makes this shape common: it
//! hoists most top-level classes out of the module IIFE but leaves some
//! inside (a class it did not recognise textually, or one that reads an
//! IIFE-local), so a hoisted class's constructor can `new` a sibling that is
//! now nested in the `__perry_cjs_factory` closure and registered only when
//! that closure body is lowered. Next's `server/lib/lru-cache.js` has exactly
//! this: `LRUCache` (hoisted) constructs `SentinelNode` (left in the IIFE
//! because its doc comment closes on the `class` line).
//!
//! The guard consults this set: a name declared as a class anywhere in the
//! module keeps the by-name `Expr::New` lowering that codegen resolves through
//! the module class table; anything else is a runtime `globalThis` lookup that throws the spec
//! `ReferenceError: X is not defined`. Only DECLARATIONS count — a named class EXPRESSION's
//! name binds inside its own body alone.
//!
//! The same walk collects `program_class_names`, which has class expressions and
//! imports too: codegen's class table is keyed by all of them.

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use crate::lower::*;

pub(crate) fn pre_scan_class_decl_names(ast_module: &ast::Module, ctx: &mut LoweringContext) {
    struct Collector<'a> {
        names: &'a mut std::collections::HashSet<String>,
        program: &'a mut std::collections::HashSet<String>,
    }
    impl Collector<'_> {
        /// `value` is a class expression that takes the name of its binding.
        fn binding(&mut self, name: Option<&str>, value: &ast::Expr) {
            let class = matches!(
                crate::lower::expr_member::unwrap_transparent(value),
                ast::Expr::Class(_)
            );
            if let Some(name) = name.filter(|_| class) {
                self.program.insert(name.to_string());
            }
        }
    }
    fn key_name(key: &ast::PropName) -> Option<&str> {
        match key {
            ast::PropName::Ident(key) => Some(key.sym.as_ref()),
            ast::PropName::Str(key) => key.value.as_str(),
            _ => None,
        }
    }
    fn pat_name(pat: &ast::Pat) -> Option<&str> {
        pat.as_ident().map(|binding| binding.id.sym.as_ref())
    }
    impl Visit for Collector<'_> {
        fn visit_class_decl(&mut self, class_decl: &ast::ClassDecl) {
            self.names.insert(class_decl.ident.sym.to_string());
            self.program.insert(class_decl.ident.sym.to_string());
            class_decl.visit_children_with(self);
        }
        fn visit_class_expr(&mut self, class: &ast::ClassExpr) {
            if let Some(ident) = &class.ident {
                self.program.insert(ident.sym.to_string());
            }
            class.visit_children_with(self);
        }
        fn visit_var_declarator(&mut self, decl: &ast::VarDeclarator) {
            if let Some(init) = &decl.init {
                self.binding(pat_name(&decl.name), init);
            }
            decl.visit_children_with(self);
        }
        fn visit_assign_pat(&mut self, pat: &ast::AssignPat) {
            self.binding(pat_name(&pat.left), &pat.right);
            pat.visit_children_with(self);
        }
        fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
            let name = assign.left.as_ident().map(|target| target.id.sym.as_ref());
            self.binding(name, &assign.right);
            assign.visit_children_with(self);
        }
        fn visit_key_value_prop(&mut self, prop: &ast::KeyValueProp) {
            self.binding(key_name(&prop.key), &prop.value);
            prop.visit_children_with(self);
        }
        fn visit_class_prop(&mut self, prop: &ast::ClassProp) {
            if let Some(value) = &prop.value {
                self.binding(key_name(&prop.key), value);
            }
            prop.visit_children_with(self);
        }
        fn visit_import_decl(&mut self, import: &ast::ImportDecl) {
            let source = import.src.value.to_string_lossy();
            let module = source.strip_prefix("node:").unwrap_or(&source);
            if import.type_only
                || crate::ir::is_native_module(module)
                || crate::ir::is_node_builtin_module(module)
            {
                return;
            }
            for specifier in &import.specifiers {
                if let ast::ImportSpecifier::Named(named) = specifier {
                    if named.is_type_only {
                        continue;
                    }
                    if let Some(imported) = &named.imported {
                        self.program.insert(imported.atom().to_string());
                    }
                }
                self.program.insert(specifier.local().sym.to_string());
            }
        }
    }
    let mut collector = Collector {
        names: &mut ctx.class_decl_names_any_depth,
        program: &mut ctx.program_class_names,
    };
    ast_module.visit_with(&mut collector);
}
