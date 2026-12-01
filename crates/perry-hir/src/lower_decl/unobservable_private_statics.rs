//! A static private field whose name nothing reads is a static block.
//!
//! `static #x = e;` with `#x` referenced nowhere else in its class body (no
//! `o.#x`, no `#x in o`, nested classes included) and no direct `eval` that
//! could name it, is unobservable as a private element: the only effect of
//! the element is evaluating `e` with `this` the class, in its place among the
//! static elements. That is exactly `static { e; }`: static fields and static
//! blocks are one ordered list, both see the class as `this` and as `super`'s
//! home, `new.target` is undefined in both, and adding a private field to the
//! freshly created class cannot fail. SWC lowers class static properties and
//! static blocks to this shape (`static #_ = this.debug = …`), which is how
//! Next.js ships every such class.
//!
//! Left alone: an initializer that is a function, class or arrow definition
//! (an anonymous one would be named `#x`), and decorated fields.
//!
//! Without the private element the class has no per-evaluation private brand,
//! so a declaration in a module factory keeps the shared class for its first
//! evaluation (#11759 (c′)) instead of a class object per evaluation.

use std::collections::HashMap;

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitMut, VisitMutWith, VisitWith};

/// Private names and `eval` mentions in one class body.
#[derive(Default)]
struct Names {
    private: HashMap<String, usize>,
    names_eval: bool,
}

impl Visit for Names {
    fn visit_private_name(&mut self, name: &ast::PrivateName) {
        *self.private.entry(name.name.to_string()).or_default() += 1;
    }
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.names_eval |= &*ident.sym == "eval";
    }
}

fn defines_function(expr: &ast::Expr) -> bool {
    match expr {
        ast::Expr::Paren(e) => defines_function(&e.expr),
        ast::Expr::TsAs(e) => defines_function(&e.expr),
        ast::Expr::TsSatisfies(e) => defines_function(&e.expr),
        ast::Expr::TsNonNull(e) => defines_function(&e.expr),
        ast::Expr::TsTypeAssertion(e) => defines_function(&e.expr),
        ast::Expr::TsConstAssertion(e) => defines_function(&e.expr),
        ast::Expr::TsInstantiation(e) => defines_function(&e.expr),
        ast::Expr::Fn(_) | ast::Expr::Class(_) | ast::Expr::Arrow(_) => true,
        _ => false,
    }
}

/// The static block `prop` is, when it is an unobservable static private field
/// of a class whose private names are `names`.
fn as_static_block(prop: &ast::PrivateProp, names: &Names) -> Option<ast::StaticBlock> {
    if !prop.is_static || !prop.decorators.is_empty() || names.names_eval {
        return None;
    }
    // The declaration itself is the one mention.
    if names.private.get(&*prop.key.name).copied() != Some(1) {
        return None;
    }
    let stmts = match &prop.value {
        None => Vec::new(),
        Some(value) if defines_function(value) => return None,
        Some(value) => vec![ast::Stmt::Expr(ast::ExprStmt {
            span: value_span(value),
            expr: value.clone(),
        })],
    };
    Some(ast::StaticBlock {
        span: prop.span,
        body: ast::BlockStmt {
            span: prop.span,
            ctxt: Default::default(),
            stmts,
        },
    })
}

fn value_span(value: &ast::Expr) -> swc_common::Span {
    swc_common::Spanned::span(value)
}

fn class_rewrites(class: &ast::Class) -> bool {
    let mut names = Names::default();
    class.body.visit_with(&mut names);
    class.body.iter().any(|member| {
        matches!(member, ast::ClassMember::PrivateProp(prop) if as_static_block(prop, &names).is_some())
    })
}

/// The module with every unobservable static private field turned into its
/// static block. `None` when there is none.
pub(crate) fn rewrite_unobservable_private_statics(module: &ast::Module) -> Option<ast::Module> {
    struct Find(bool);
    impl Visit for Find {
        fn visit_class(&mut self, class: &ast::Class) {
            self.0 |= class_rewrites(class);
            class.visit_children_with(self);
        }
    }
    struct Rewrite;
    impl VisitMut for Rewrite {
        fn visit_mut_class(&mut self, class: &mut ast::Class) {
            // Inner classes first: their private names are counted in the
            // outer body as written, and rewriting them only removes mentions.
            class.visit_mut_children_with(self);
            let mut names = Names::default();
            class.body.visit_with(&mut names);
            for member in &mut class.body {
                if let ast::ClassMember::PrivateProp(prop) = member {
                    if let Some(block) = as_static_block(prop, &names) {
                        *member = ast::ClassMember::StaticBlock(block);
                    }
                }
            }
        }
    }
    let mut find = Find(false);
    module.visit_with(&mut find);
    if !find.0 {
        return None;
    }
    let mut module = module.clone();
    module.visit_mut_with(&mut Rewrite);
    Some(module)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn members(src: &str) -> Vec<&'static str> {
        let module = perry_parser::parse_typescript(src, "ups.ts").expect("source parses");
        let module = rewrite_unobservable_private_statics(&module).unwrap_or(module);
        struct Kinds(Vec<&'static str>);
        impl Visit for Kinds {
            fn visit_class_member(&mut self, m: &ast::ClassMember) {
                self.0.push(match m {
                    ast::ClassMember::StaticBlock(_) => "block",
                    ast::ClassMember::PrivateProp(_) => "private",
                    _ => "other",
                });
                m.visit_children_with(self);
            }
        }
        let mut kinds = Kinds(Vec::new());
        module.visit_with(&mut kinds);
        kinds.0
    }

    #[test]
    fn unreferenced_static_private_is_a_block() {
        assert_eq!(
            members("class C { static #_ = this.debug = 1; m() {} }"),
            ["block", "other"]
        );
        assert_eq!(members("class C { static #_; }"), ["block"]);
    }

    #[test]
    fn referenced_or_observable_private_stays() {
        assert_eq!(
            members("class C { static #x = 1; static g() { return C.#x; } }"),
            ["private", "other"]
        );
        assert_eq!(
            members("class C { static #x = 1; static h(o) { return #x in o; } }"),
            ["private", "other"]
        );
        assert_eq!(
            members("class C { static #x = 1; m() { return eval('1'); } }"),
            ["private", "other"]
        );
        assert_eq!(
            members("class C { static #f = function () {}; }"),
            ["private"]
        );
        assert_eq!(members("class C { static #k = class {}; }"), ["private"]);
        assert_eq!(members("class C { #i = 1; }"), ["private"]);
        assert_eq!(
            members("class C { static #x = 1; m() { return class { g(o) { return o.#x; } }; } }"),
            ["private", "other", "other"]
        );
    }
}
