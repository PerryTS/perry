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
    (scan.found && !function.is_generator).then(|| bind(ctx))
}

/// [`begin`] for an arrow in a field initializer: no member body around it
/// keeps the evaluation.
pub(crate) fn begin_field_arrow(ctx: &mut LoweringContext, arrow: &ast::ArrowExpr) -> Option<u32> {
    let class = ctx.private_scopes.len();
    if !ctx.in_class_field_init
        || class == 0
        || ctx.private_brand_stack.last().map(|(_, depth)| *depth) == Some(class)
    {
        return None;
    }
    let mut scan = OuterNames::default();
    arrow.visit_children_with(&mut scan);
    scan.found.then(|| bind(ctx))
}

fn bind(ctx: &mut LoweringContext) -> u32 {
    let id = ctx.define_local(BRAND.into(), crate::types::Type::Any);
    ctx.private_brand_stack.push((id, ctx.private_scopes.len()));
    id
}

pub(super) fn finish(
    ctx: &mut LoweringContext,
    body: &mut Vec<Stmt>,
    brand: Option<u32>,
    function: &ast::Function,
) {
    release(ctx, brand);
    let suspends = function.is_async || function.is_generator;
    if !suspends {
        run_in_outer_evaluation(ctx, body, function.span);
    }
    keep(body, brand);
}

pub(crate) fn release(ctx: &mut LoweringContext, brand: Option<u32>) {
    if let Some(id) = brand {
        let bound = ctx.private_brand_stack.pop();
        assert_eq!(bound.map(|(id, _)| id), Some(id));
    }
}

/// Bind the evaluation at the start of `body`.
pub(crate) fn keep(body: &mut Vec<Stmt>, brand: Option<u32>) {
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

/// Make a synchronous `body` of a nested class run with the evaluations of the
/// classes around it whose private names it reads. An arrow needs its own: it
/// can outlive the member around it, and a field initializer has none.
pub(crate) fn run_in_outer_evaluation(
    ctx: &LoweringContext,
    body: &mut Vec<Stmt>,
    span: swc_common::Span,
) {
    if ctx.private_brand_stack.is_empty() {
        return;
    }
    let mut read = HashSet::new();
    body.iter().for_each(|stmt| stmt_reads(stmt, &mut read));
    let inner = ctx.private_scopes.len();
    let outer: Vec<_> = ctx
        .private_brand_stack
        .iter()
        .filter(|(_, depth)| {
            *depth < inner && read.contains(&ctx.private_scopes[depth - 1].class_id)
        })
        .collect();
    if outer.is_empty() {
        return;
    }
    let own = std::mem::take(body);
    body.extend(outer.iter().map(|(brand, _)| {
        Stmt::Expr(Expr::PrivateLexicalBrandPush(Box::new(Expr::LocalGet(
            *brand,
        ))))
    }));
    let pop = Stmt::Expr(Expr::PrivateLexicalBrandPop);
    body.push(Stmt::Try {
        byte_offset: span.lo.0,
        body: own,
        catch: None,
        finally: Some(vec![pop; outer.len()]),
        forof_completion: None,
    });
}

/// Collect the classes whose private names `stmt` reads.
fn stmt_reads(stmt: &Stmt, read: &mut HashSet<u32>) {
    crate::walker::stmt_any_expr(stmt, &mut |expr| {
        expr_reads(expr, read);
        false
    });
}

fn expr_reads(expr: &Expr, read: &mut HashSet<u32>) {
    match expr {
        Expr::PrivateGuard { class_id, .. } | Expr::PrivateBrandCheck { class_id, .. } => {
            read.insert(*class_id);
        }
        Expr::Closure { body, .. } => body.iter().for_each(|stmt| stmt_reads(stmt, read)),
        _ => {}
    }
    crate::walker::walk_expr_children(expr, &mut |child| expr_reads(child, read));
}
