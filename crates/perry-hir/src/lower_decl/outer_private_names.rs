//! A class nested in a method that reads the private names of the class around
//! it. Those names belong to one evaluation of the outer class, which the
//! nested class's own `this` does not tell. The outer method keeps its
//! evaluation in a binding, and the nested members run with it.

use crate::ir::*;
use crate::lower::*;
use std::collections::HashSet;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

const BRAND: &str = "__perry_outer_private_brand";

/// Finds a private name in a nested class that the class does not declare.
#[derive(Default)]
struct OuterNames {
    declared: Vec<HashSet<String>>,
    found: bool,
}

impl Visit for OuterNames {
    fn visit_class(&mut self, class: &ast::Class) {
        let names = class.body.iter().filter_map(|member| match member {
            ast::ClassMember::PrivateMethod(m) => Some(m.key.name.to_string()),
            ast::ClassMember::PrivateProp(p) => Some(p.key.name.to_string()),
            _ => None,
        });
        self.declared.push(names.collect());
        class.visit_children_with(self);
        self.declared.pop();
    }
    fn visit_private_name(&mut self, name: &ast::PrivateName) {
        self.found |= !self.declared.is_empty()
            && !self
                .declared
                .iter()
                .any(|names| names.contains(&*name.name));
    }
}

/// The binding of the evaluation, when a class nested in `function` needs it.
pub(super) fn begin(ctx: &mut LoweringContext, function: &ast::Function) -> Option<u32> {
    let mut scan = OuterNames::default();
    function.visit_children_with(&mut scan);
    // The body of a generator starts running at its first `next()`.
    if !scan.found || function.is_generator {
        return None;
    }
    let id = ctx.define_local(BRAND.into(), crate::types::Type::Any);
    ctx.private_brand_stack.push((id, ctx.private_scopes.len()));
    Some(id)
}

pub(super) fn finish(
    ctx: &mut LoweringContext,
    body: &mut Vec<Stmt>,
    brand: Option<u32>,
    function: &ast::Function,
) {
    if let Some(id) = brand {
        let bound = ctx.private_brand_stack.pop();
        assert_eq!(bound.map(|(id, _)| id), Some(id));
    }
    let suspends = function.is_async || function.is_generator;
    if !suspends {
        run_in_outer_evaluation(ctx, body, function.span);
    }
    if let Some(id) = brand {
        let evaluation = Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id,
            name: BRAND.into(),
            ty: crate::types::Type::Any,
            mutable: false,
            init: Some(Expr::PrivateLexicalBrand(Box::new(Expr::This))),
        };
        body.insert(0, evaluation);
    }
}

/// Make a synchronous `body` of a nested class run with the outer evaluation,
/// when it reads one of the outer private names. An arrow needs its own: it can
/// outlive the member around it, and a field initializer has none.
pub(crate) fn run_in_outer_evaluation(
    ctx: &LoweringContext,
    body: &mut Vec<Stmt>,
    span: swc_common::Span,
) {
    let depth = ctx.private_scopes.len();
    let outer = ctx.private_brand_stack.iter().rev().find(|b| b.1 < depth);
    if let Some(&(outer, _)) = outer.filter(|_| reads_outer_name(ctx, body)) {
        let own = std::mem::take(body);
        *body = vec![
            Stmt::Expr(Expr::PrivateLexicalBrandPush(Box::new(Expr::LocalGet(
                outer,
            )))),
            Stmt::Try {
                byte_offset: span.lo.0,
                body: own,
                catch: None,
                finally: Some(vec![Stmt::Expr(Expr::PrivateLexicalBrandPop)]),
                forof_completion: None,
            },
        ];
    }
}

fn reads_outer_name(ctx: &LoweringContext, body: &[Stmt]) -> bool {
    let Some(own) = ctx.private_scopes.last().map(|scope| scope.class_id) else {
        return false;
    };
    body.iter().any(|stmt| stmt_reads(stmt, own))
}

fn stmt_reads(stmt: &Stmt, own: u32) -> bool {
    crate::walker::stmt_any_expr(stmt, &mut |expr| expr_reads(expr, own))
}

fn expr_reads(expr: &Expr, own: u32) -> bool {
    match expr {
        Expr::PrivateGuard { class_id, .. } | Expr::PrivateBrandCheck { class_id, .. }
            if *class_id != own =>
        {
            return true;
        }
        Expr::Closure { body, .. } if body.iter().any(|stmt| stmt_reads(stmt, own)) => {
            return true;
        }
        _ => {}
    }
    let mut found = false;
    crate::walker::walk_expr_children(expr, &mut |child| found |= expr_reads(child, own));
    found
}
