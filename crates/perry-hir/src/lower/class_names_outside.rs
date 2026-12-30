//! Class declarations of a block or function whose name is also used outside
//! of it.
//!
//! Classes are registered by name, so such a use found the class. Its
//! declaration takes the path of one whose name is taken: it is registered
//! under a name of its own, which only its scope sees
//! (`LoweringContext::mint_class_rename`), and the use outside names whatever
//! else has the name there, or nothing. A use inside the scope of another
//! class of the same name belongs to that one. Types name no value. A class of
//! the module's top level, of a namespace, or of the function the CommonJS
//! wrapper evaluates a module in, counts as visible to the whole module: the
//! hoister moves code out of that function.

use std::collections::{HashMap, HashSet};

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// The offsets of the declared identifiers, and the names.
pub(super) fn find(module: &ast::Module) -> (HashSet<u32>, HashSet<String>) {
    let mut names = Names::default();
    names.seen_everywhere(&module.body);
    module.visit_with(&mut names);
    let (mut found, mut outside_names) = (HashSet::new(), HashSet::new());
    for (name, classes) in &names.classes {
        let Some(uses) = names.uses.get(name) else {
            continue;
        };
        if names.everywhere.contains(name) {
            continue;
        }
        // The outermost scopes in source order: two scopes are nested or apart.
        let mut scopes: Vec<(u32, u32)> = classes.iter().map(|(_, scope)| *scope).collect();
        scopes.sort_unstable();
        scopes.dedup_by(|inner, outer| inner.0 < outer.1);
        let outside = |at: &u32| match scopes.partition_point(|(lo, _)| lo <= at) {
            0 => true,
            before => *at >= scopes[before - 1].1,
        };
        if uses.iter().any(outside) {
            found.extend(classes.iter().map(|(declared, _)| *declared));
            outside_names.insert(name.clone());
        }
    }
    (found, outside_names)
}

/// Start and end offsets.
type Span = (u32, u32);

#[derive(Default)]
struct Names {
    /// By name: where the class is declared and the scope that sees it.
    classes: HashMap<String, Vec<(u32, Span)>>,
    uses: HashMap<String, Vec<u32>>,
    /// Names of the classes the whole module sees.
    everywhere: HashSet<String>,
}

impl Names {
    fn everywhere(&mut self, class: &ast::Ident) {
        self.everywhere.insert(class.sym.to_string());
    }

    /// The classes a module or a namespace declares directly.
    fn seen_everywhere(&mut self, items: &[ast::ModuleItem]) {
        use ast::{Decl::Class, DefaultDecl, ModuleDecl, ModuleItem::ModuleDecl as Declares};
        for item in items {
            match item {
                ast::ModuleItem::Stmt(ast::Stmt::Decl(Class(class))) => {
                    self.everywhere(&class.ident)
                }
                Declares(ModuleDecl::ExportDecl(export)) => {
                    if let Class(class) = &export.decl {
                        self.everywhere(&class.ident);
                    }
                }
                Declares(ModuleDecl::ExportDefaultDecl(export)) => {
                    if let DefaultDecl::Class(ast::ClassExpr {
                        ident: Some(name), ..
                    }) = &export.decl
                    {
                        self.everywhere(name);
                    }
                }
                _ => {}
            }
        }
    }

    fn seen_in_factory(&mut self, stmt: &ast::Stmt) {
        if let ast::Stmt::Decl(ast::Decl::Class(class)) = stmt {
            self.everywhere(&class.ident);
        }
    }

    fn scope<'a>(&mut self, span: (u32, u32), stmts: impl Iterator<Item = &'a ast::Stmt>) {
        for stmt in stmts {
            if let ast::Stmt::Decl(ast::Decl::Class(class)) = stmt {
                self.classes
                    .entry(class.ident.sym.to_string())
                    .or_default()
                    .push((class.ident.span.lo.0, span));
            }
        }
    }
}

/// The body of the arrow in `((..) => { .. })(..);`.
fn called_arrow(stmt: &ast::Stmt) -> Option<&ast::FunctionBody> {
    let call = stmt.as_expr()?.expr.as_call()?;
    let callee = call.callee.as_expr()?;
    let arrow = callee.as_paren().map_or(callee, |paren| &paren.expr);
    match &*arrow.as_arrow()?.body {
        ast::ArrowFunctionBody::FunctionBody(body) => Some(body),
        ast::ArrowFunctionBody::Expr(_) => None,
    }
}

impl Visit for Names {
    fn visit_ident(&mut self, ident: &ast::Ident) {
        self.uses
            .entry(ident.sym.to_string())
            .or_default()
            .push(ident.span.lo.0);
    }

    fn visit_ts_type(&mut self, _: &ast::TsType) {}

    fn visit_class_decl(&mut self, class: &ast::ClassDecl) {
        class.class.visit_with(self);
    }

    fn visit_ts_module_block(&mut self, namespace: &ast::TsModuleBlock) {
        self.seen_everywhere(&namespace.body);
        namespace.visit_children_with(self);
    }

    fn visit_fn_decl(&mut self, f: &ast::FnDecl) {
        if f.ident.sym == *super::early_class_use::CJS_FACTORY {
            for stmt in f.function.body.iter().flat_map(|body| &body.stmts) {
                self.seen_in_factory(stmt);
                // A body with a `return` of its own is an arrow called there.
                if let Some(body) = called_arrow(stmt) {
                    body.stmts.iter().for_each(|s| self.seen_in_factory(s));
                }
            }
        }
        f.visit_children_with(self);
    }

    fn visit_block_stmt(&mut self, block: &ast::BlockStmt) {
        self.scope((block.span.lo.0, block.span.hi.0), block.stmts.iter());
        block.visit_children_with(self);
    }

    fn visit_function_body(&mut self, body: &ast::FunctionBody) {
        self.scope((body.span.lo.0, body.span.hi.0), body.stmts.iter());
        body.visit_children_with(self);
    }

    fn visit_switch_stmt(&mut self, switch: &ast::SwitchStmt) {
        let cases = switch.cases.iter().flat_map(|case| &case.cons);
        self.scope((switch.span.lo.0, switch.span.hi.0), cases);
        switch.visit_children_with(self);
    }
}

#[cfg(test)]
mod tests {
    use swc_ecma_ast as ast;
    use swc_ecma_visit::{Visit, VisitWith};

    fn outside(src: &str) -> Vec<String> {
        struct Found(std::collections::HashSet<u32>, Vec<String>);
        impl Visit for Found {
            fn visit_class_decl(&mut self, d: &ast::ClassDecl) {
                if self.0.contains(&d.ident.span.lo.0) {
                    self.1.push(d.ident.sym.to_string());
                }
                d.visit_children_with(self);
            }
        }
        let module = perry_parser::parse_typescript(src, "outside.ts").expect("source parses");
        let mut found = Found(super::find(&module).0, Vec::new());
        module.visit_with(&mut found);
        found.1
    }

    #[test]
    fn a_use_outside_the_scope_counts() {
        assert_eq!(
            outside(
                "typeof A; { class A {} class B {} new B(); }
                 function f(x = C) { class C {} class D { m() { return D; } } }
                 const g = () => { class E {} }; E;
                 switch (F) { case 1: class F {} class G {} }"
            ),
            ["A", "C", "E"]
        );
    }

    #[test]
    fn a_use_of_another_class_of_the_name_does_not_count() {
        assert_eq!(
            outside("{ class A {} new A(); } { class A {} { class A {} } } let a: A; class B {}"),
            Vec::<String>::new()
        );
    }

    #[test]
    fn a_class_the_whole_module_sees_does_not_count() {
        assert_eq!(
            outside(
                "class A {} { class A {} } new A(); export class B {} { class B {} } new B();
                 class S { m() { return new N(); } }
                 { class D {} class M {} class P {} } new D(); new M(); new P();
                 export default class D {} namespace Q { export class M {} class P {} }
                 class T { m() { return new R(); } }
                 function __perry_cjs_factory() {
                     class N {} { class O {} } O;
                     ((module) => { class R {} { class U {} } U; })(module);
                 }"
            ),
            ["O", "U"]
        );
    }
}
