//! Class declarations in a function that nested code can reach before they
//! run.
//!
//! A class declaration evaluated at most once (`run_once`) is read by its
//! static name, with no binding, so a method or closure that runs before the
//! declaration would find the class and an environment nobody has filled.
//! These declarations take the path of one that may be evaluated repeatedly:
//! its binding has a dead zone, and a read in it throws the ReferenceError.
//!
//! A reference counts when its statement stands before the declaration in the
//! list that declares the class, or inside a function declaration of the list
//! that such a statement names, directly or through another one. In a `switch`
//! any reference outside the declaration counts, because a case can be entered
//! past it. Names are compared without scope resolution, which can only add
//! declarations. Module-level declarations belong to `class_tdz`. The body of
//! the CommonJS wrapper is the module's top level and is left out too.

use std::collections::{HashMap, HashSet};

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// The function the CommonJS wrapper evaluates a module in.
pub(super) const CJS_FACTORY: &str = "__perry_cjs_factory";

/// Spans `(lo, hi)` of the declarations.
pub(super) fn spans(module: &ast::Module) -> HashSet<(u32, u32)> {
    let mut early = Early::default();
    module.visit_with(&mut early);
    early.found
}

#[derive(Default)]
struct Early {
    found: HashSet<(u32, u32)>,
    /// Inside the wrapper's function, outside any nested one.
    wrapper: bool,
}

#[derive(Default)]
struct Names(HashSet<String>);

impl Visit for Names {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.0.insert(ident.sym.to_string());
    }
}

fn names(stmt: &ast::Stmt) -> HashSet<String> {
    let mut names = Names::default();
    stmt.visit_with(&mut names);
    names.0
}

fn declared_class(stmt: &ast::Stmt) -> Option<&ast::ClassDecl> {
    match stmt {
        ast::Stmt::Decl(ast::Decl::Class(class)) => Some(class),
        _ => None,
    }
}

impl Early {
    fn list<'a>(&mut self, stmts: impl Iterator<Item = &'a ast::Stmt> + Clone, any_order: bool) {
        if self.wrapper || !stmts.clone().any(|s| declared_class(s).is_some()) {
            return;
        }
        let named: Vec<HashSet<String>> = stmts.clone().map(names).collect();
        let functions: HashMap<&str, usize> = stmts
            .clone()
            .enumerate()
            .filter_map(|(at, stmt)| match stmt {
                ast::Stmt::Decl(ast::Decl::Fn(f)) => Some((f.ident.sym.as_str(), at)),
                _ => None,
            })
            .collect();
        // The names earlier statements can reach, through the function
        // declarations they name.
        let mut reached: HashSet<&str> = HashSet::new();
        for (at, stmt) in stmts.enumerate() {
            if let Some(class) = declared_class(stmt) {
                let name = class.ident.sym.as_str();
                let others = || named.iter().enumerate().filter(|(other, _)| *other != at);
                if reached.contains(name) || (any_order && others().any(|(_, n)| n.contains(name)))
                {
                    let span = class.class.span;
                    self.found.insert((span.lo.0, span.hi.0));
                }
            }
            let mut next: Vec<&str> = match stmt {
                // A declaration alone runs nothing.
                ast::Stmt::Decl(ast::Decl::Fn(_)) => continue,
                _ => named[at].iter().map(String::as_str).collect(),
            };
            while let Some(name) = next.pop() {
                if reached.insert(name) {
                    if let Some(at) = functions.get(name) {
                        next.extend(named[*at].iter().map(String::as_str));
                    }
                }
            }
        }
    }

    fn nested(&mut self, wrapper: bool, visit: impl FnOnce(&mut Self)) {
        let outer = std::mem::replace(&mut self.wrapper, wrapper);
        visit(self);
        self.wrapper = outer;
    }
}

impl Visit for Early {
    fn visit_block_stmt(&mut self, block: &ast::BlockStmt) {
        self.list(block.stmts.iter(), false);
        block.visit_children_with(self);
    }

    fn visit_function_body(&mut self, body: &ast::FunctionBody) {
        self.list(body.stmts.iter(), false);
        body.visit_children_with(self);
    }

    fn visit_switch_stmt(&mut self, switch: &ast::SwitchStmt) {
        self.list(switch.cases.iter().flat_map(|case| &case.cons), true);
        switch.visit_children_with(self);
    }

    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        let wrapper = f.ident.sym == *CJS_FACTORY;
        self.nested(wrapper, |v| f.function.visit_children_with(v));
    }

    fn visit_function(&mut self, f: &ast::Function) {
        self.nested(false, |v| f.visit_children_with(v));
    }

    fn visit_arrow_expr(&mut self, f: &ast::ArrowExpr) {
        self.nested(false, |v| f.visit_children_with(v));
    }

    fn visit_class(&mut self, c: &ast::Class) {
        self.nested(false, |v| c.visit_children_with(v));
    }
}

#[cfg(test)]
mod tests {
    use swc_ecma_ast as ast;
    use swc_ecma_visit::{Visit, VisitWith};

    fn early(src: &str) -> Vec<String> {
        struct Found(std::collections::HashSet<(u32, u32)>, Vec<String>);
        impl Visit for Found {
            fn visit_class_decl(&mut self, d: &ast::ClassDecl) {
                if self.0.contains(&(d.class.span.lo.0, d.class.span.hi.0)) {
                    self.1.push(d.ident.sym.to_string());
                }
                d.visit_children_with(self);
            }
        }
        let module = perry_parser::parse_typescript(src, "early.ts").expect("source parses");
        let mut found = Found(super::spans(&module), Vec::new());
        module.visit_with(&mut found);
        found.1
    }

    #[test]
    fn a_reference_in_an_earlier_statement_counts() {
        assert_eq!(
            early(
                "(() => { class A { m() { return new B(); } } new A(); class B {} class C {} })();
                 { const f = () => D; class D {} class E {} new E(); }"
            ),
            ["B", "D"]
        );
    }

    #[test]
    fn a_function_declaration_counts_where_an_earlier_statement_names_it() {
        assert_eq!(
            early(
                "(() => { f(); class A {} class B {} class C {}
                   function f() { return g(); } function g() { new A(); } function h() { new B(); }
                   h(); new C(); })();"
            ),
            ["A"]
        );
    }

    #[test]
    fn any_other_case_of_a_switch_counts() {
        assert_eq!(
            early("switch (1) { case 0: class A {} break; case 1: new A(); case 2: class B {} }"),
            ["A"]
        );
    }

    #[test]
    fn the_top_level_does_not_count() {
        assert_eq!(
            early(
                "const f = () => A; class A {}
                 function __perry_cjs_factory() { const g = () => B; class B {}
                   (() => { const h = () => C; class C {} })(); }"
            ),
            ["C"]
        );
    }
}
