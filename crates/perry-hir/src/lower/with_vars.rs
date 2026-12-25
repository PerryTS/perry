//! `var` declarations of a `with` body.
//!
//! The binding belongs to the enclosing function, outside the object, so what
//! is left in the body is the write: `var P = e` is `P = e` and
//! `for (var P of e)` is `for (P of e)`, which ask the object for each name.

use std::borrow::Cow;

use swc_ecma_ast as ast;
use swc_ecma_visit::{VisitMut, VisitMutWith};

use super::LoweringContext;
use crate::types::Type;

/// The body of a `with` statement with every `var` write as an assignment.
/// Runs before the object's scope is entered, so that a binding made here lies
/// outside it.
pub(crate) fn var_writes_as_assignments<'a>(
    ctx: &mut LoweringContext,
    body: &'a ast::Stmt,
) -> Cow<'a, ast::Stmt> {
    let mut names = Vec::new();
    crate::lower_decl::collect_var_binding_names_from_stmt(body, &mut names);
    if names.is_empty() {
        return Cow::Borrowed(body);
    }
    for name in names {
        ctx.var_binding(&name, Type::Any);
    }
    let mut body = body.clone();
    body.visit_mut_with(&mut VarWrites);
    Cow::Owned(body)
}

struct VarWrites;

fn is_var(decl: &ast::VarDecl) -> bool {
    decl.kind == ast::VarDeclKind::Var && !decl.declare
}

/// `P = e` for each declarator with an initializer.
fn assignments(decl: &ast::VarDecl) -> Vec<Box<ast::Expr>> {
    let assign = |one: &ast::VarDeclarator| {
        let left = match &one.name {
            ast::Pat::Ident(name) => ast::SimpleAssignTarget::Ident(name.clone()).into(),
            ast::Pat::Array(list) => ast::AssignTargetPat::Array(list.clone()).into(),
            ast::Pat::Object(object) => ast::AssignTargetPat::Object(object.clone()).into(),
            _ => return None,
        };
        Some(Box::new(ast::Expr::Assign(ast::AssignExpr {
            span: one.span,
            op: ast::AssignOp::Assign,
            left,
            right: one.init.clone()?,
        })))
    };
    decl.decls.iter().filter_map(assign).collect()
}

fn head_target(left: &mut ast::ForHead) {
    if let ast::ForHead::VarDecl(decl) = left {
        if let ([one], true) = (decl.decls.as_slice(), is_var(decl)) {
            if one.init.is_none() {
                *left = ast::ForHead::Pat(Box::new(one.name.clone()));
            }
        }
    }
}

impl VisitMut for VarWrites {
    fn visit_mut_stmt(&mut self, stmt: &mut ast::Stmt) {
        match stmt {
            ast::Stmt::Decl(ast::Decl::Var(decl)) if is_var(decl) => {
                let statement = |expr: Box<ast::Expr>| {
                    ast::Stmt::Expr(ast::ExprStmt {
                        span: decl.span,
                        expr,
                    })
                };
                *stmt = ast::Stmt::Block(ast::BlockStmt {
                    span: decl.span,
                    ctxt: decl.ctxt,
                    stmts: assignments(decl).into_iter().map(statement).collect(),
                });
                return;
            }
            ast::Stmt::For(one) => {
                if let Some(ast::VarDeclOrExpr::VarDecl(decl)) = &one.init {
                    if is_var(decl) {
                        let exprs = assignments(decl);
                        one.init = (!exprs.is_empty()).then(|| {
                            let span = decl.span;
                            let all = ast::Expr::Seq(ast::SeqExpr { span, exprs });
                            ast::VarDeclOrExpr::Expr(Box::new(all))
                        });
                    }
                }
            }
            ast::Stmt::ForIn(one) => head_target(&mut one.left),
            ast::Stmt::ForOf(one) => head_target(&mut one.left),
            _ => {}
        }
        stmt.visit_mut_children_with(self);
    }

    /// A function or class in the body has `var` bindings of its own.
    fn visit_mut_expr(&mut self, _: &mut ast::Expr) {}
    fn visit_mut_decl(&mut self, _: &mut ast::Decl) {}
}

#[cfg(test)]
mod tests {
    use crate::ir::*;
    use crate::types::Type;

    /// Passes that reason about a variable from its `LocalSet`s see the write
    /// of a `with` body: the variable does not keep the type of its start.
    #[test]
    fn a_with_write_that_falls_to_a_variable_is_a_local_set() {
        for (start, write, typed) in [
            ("1", "s = 'ab'", true),
            ("1", "var s = 'ab'", true),
            ("null", "s = {}", true),
            ("[1]", "with (o) { s = {} }", true),
            ("1", "[s] = ['ab']", false),
            ("1", "for (var s of ['ab']);", false),
        ] {
            let source =
                format!("function run(o) {{ var s = {start}; with (o) {{ {write} }} return s; }}");
            let parsed = perry_parser::parse_typescript(&source, "with.js").expect("parses");
            let module = crate::lower::lower_module(&parsed, "with", "with.js").expect("lowers");
            let run = module.functions.iter().find(|f| f.name == "run");
            let (mut stores, mut hidden) = (0, 0);
            for stmt in &run.expect("run").body {
                if let Stmt::Let { name, ty, .. } = stmt {
                    let kept = typed && name == "s" && *ty != Type::Any;
                    assert!(!kept, "{start} {write}: {ty:?}");
                }
            }
            crate::walker::module_for_each_expr(&module, &mut |e| {
                stores += usize::from(matches!(e, Expr::LocalSet(..)));
                hidden += usize::from(matches!(e, Expr::WithSet { .. }));
            });
            assert!(stores > 0 && hidden == 0, "{write}: {stores} {hidden}");
        }
    }
}
