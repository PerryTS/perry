//! A method's lexical home binding, also captured by its arrows.
use crate::ir::*;
use crate::lower::expr_assign::lower_rhs_with_assignment_name;
use crate::lower::*;
use swc_common::Spanned;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// Finds a `super` property, or only one in code that does not run as the
/// member's own: an arrow, an object literal (it can be built by a function of
/// its own) and the heritage and computed names of a nested class, which take
/// the `super` around that class (ECMA-262 15.7.14).
pub(super) struct SuperProperties {
    counts: bool,
    found: bool,
}

impl Visit for SuperProperties {
    fn visit_super_prop_expr(&mut self, prop: &ast::SuperPropExpr) {
        self.found |= self.counts;
        prop.visit_children_with(self);
    }
    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        self.found |= crate::eval_classifier::is_eval_of_super(call);
        call.visit_children_with(self);
    }
    fn visit_arrow_expr(&mut self, arrow: &ast::ArrowExpr) {
        self.inside(|v| arrow.visit_children_with(v));
    }
    fn visit_object_lit(&mut self, object: &ast::ObjectLit) {
        self.inside(|v| object.visit_children_with(v));
    }
    // An accessor of a literal has the literal's own home, as a method has.
    fn visit_getter_prop(&mut self, getter: &ast::GetterProp) {
        getter.key.visit_with(self);
    }
    fn visit_setter_prop(&mut self, setter: &ast::SetterProp) {
        setter.key.visit_with(self);
    }
    fn visit_class(&mut self, class: &ast::Class) {
        self.inside(|v| {
            class.super_class.visit_with(v);
            for member in &class.body {
                match member {
                    ast::ClassMember::Method(m) => m.key.visit_with(v),
                    ast::ClassMember::ClassProp(p) => p.key.visit_with(v),
                    ast::ClassMember::AutoAccessor(a) => a.key.visit_with(v),
                    _ => {}
                }
            }
        });
    }
    fn visit_function(&mut self, _: &ast::Function) {}
}

impl SuperProperties {
    fn inside(&mut self, visit: impl FnOnce(&mut Self)) {
        let outside = std::mem::replace(&mut self.counts, true);
        visit(self);
        self.counts = outside;
    }
}

fn arrow_reads_super<N: VisitWith<SuperProperties>>(code: &N) -> bool {
    reads_super(code, false)
}

fn reads_super<N: VisitWith<SuperProperties>>(code: &N, outside_arrows: bool) -> bool {
    let mut scan = SuperProperties {
        counts: outside_arrows,
        found: false,
    };
    code.visit_with(&mut scan);
    scan.found
}

pub(super) fn begin(ctx: &mut LoweringContext, function: &ast::Function) -> Option<u32> {
    let mut scan = SuperProperties {
        counts: true,
        found: false,
    };
    function.visit_children_with(&mut scan);
    if !scan.found {
        return None;
    }
    Some(declare(ctx))
}

/// [`begin`] for a constructor, with the initializers it runs. Its own code
/// knows its class: only the code [`SuperProperties`] names needs the binding.
pub(super) fn begin_for_arrows<N: VisitWith<SuperProperties>>(
    ctx: &mut LoweringContext,
    code: &N,
    initializers: &[&ast::ClassProp],
) -> Option<u32> {
    let reads = arrow_reads_super(code) || initializers.iter().any(|p| arrow_reads_super(*p));
    reads.then(|| declare(ctx))
}

/// [`begin`] for a static block. All of it reads the binding: the class is the
/// one of this evaluation, which only `this` names.
pub(super) fn begin_static_block(
    ctx: &mut LoweringContext,
    block: &ast::StaticBlock,
) -> Option<u32> {
    reads_super(block, true).then(|| declare(ctx))
}

/// Lowers a class member without the homes of the classes around it: its own
/// `super` is never theirs.
pub(super) fn outside_homes<T>(
    ctx: &mut LoweringContext,
    lower: impl FnOnce(&mut LoweringContext) -> T,
) -> T {
    let outer = std::mem::take(&mut ctx.object_super_home_stack);
    let result = lower(ctx);
    ctx.object_super_home_stack = outer;
    result
}

/// Lowers a field initializer. An arrow in it that reads `super` captures the
/// home, bound around the initializer, and so does all of a static one: it runs
/// in the code around the class, whose own class is another.
fn lower_initializer(
    ctx: &mut LoweringContext,
    value: &ast::Expr,
    is_static: bool,
    in_arrow: bool,
    lower: impl FnOnce(&mut LoweringContext) -> anyhow::Result<Expr>,
) -> anyhow::Result<Expr> {
    if !reads_super(value, is_static || in_arrow) {
        return outside_homes(ctx, lower);
    }
    // Never a module-level binding, which an arrow would not capture.
    let id = ctx.fresh_local();
    ctx.locals.push((HOME.into(), id, crate::types::Type::Any));
    ctx.object_super_home_stack.push(id);
    let body = lower(ctx);
    assert_eq!(ctx.object_super_home_stack.pop(), Some(id));
    if let Some(index) = ctx.locals.iter().rposition(|entry| entry.1 == id) {
        ctx.locals.remove(index);
    }
    // `this` in a static initializer is the class.
    let home = if is_static {
        Expr::This
    } else {
        home_of_current_class(ctx, false)
    };
    Ok(Expr::ScopedTemp {
        id,
        value: Box::new(home),
        body: Box::new(body?),
    })
}

/// The value of the field initializer `value`. `name` is the field's name,
/// which NamedEvaluation gives an anonymous function or class.
///
/// A static initializer runs when the class is defined, like a computed key.
/// An instance initializer is the body of a method that runs once per
/// construction (15.7.10 ClassFieldDefinitionEvaluation), and a class
/// expression in it is another class each time (15.7.14). So one that
/// evaluates a class is lowered as such a body: an arrow, called in place.
pub(super) fn lower_field_value(
    ctx: &mut LoweringContext,
    value: &ast::Expr,
    name: Option<&str>,
    is_static: bool,
) -> anyhow::Result<Expr> {
    let name = name.map(str::to_string);
    let in_arrow = !is_static && evaluates_class(value);
    lower_initializer(ctx, value, is_static, in_arrow, |ctx| {
        if is_static {
            return lower_rhs_with_assignment_name(ctx, value, name);
        }
        with_pending_forward_class_bindings_hidden(ctx, |ctx| {
            if !in_arrow {
                return lower_rhs_with_assignment_name(ctx, value, name);
            }
            let arrow = ast::Expr::Arrow(ast::ArrowExpr {
                span: value.span(),
                body: Box::new(ast::ArrowFunctionBody::Expr(Box::new(value.clone()))),
                ..Default::default()
            });
            ctx.arrow_result_name = name;
            Ok(Expr::Call {
                callee: Box::new(lower_expr(ctx, &arrow)?),
                args: Vec::new(),
                type_args: Vec::new(),
                byte_offset: value.span().lo.0,
                byte_end: 0,
                callee_text: None,
            })
        })
    })
}

/// Whether evaluating `value` evaluates a class expression of its own code.
fn evaluates_class(value: &ast::Expr) -> bool {
    struct Classes(bool);
    impl Visit for Classes {
        fn visit_class(&mut self, _: &ast::Class) {
            self.0 = true;
        }
        fn visit_arrow_expr(&mut self, _: &ast::ArrowExpr) {}
        fn visit_function(&mut self, _: &ast::Function) {}
    }
    let mut scan = Classes(false);
    value.visit_with(&mut scan);
    scan.0
}

const HOME: &str = "__perry_method_home";

fn home_of_current_class(ctx: &LoweringContext, is_static: bool) -> Expr {
    Expr::ClassMethodHome {
        class_name: ctx.current_class.clone().expect("class member"),
        is_static,
    }
}

fn declare(ctx: &mut LoweringContext) -> u32 {
    let id = ctx.define_local(HOME.into(), crate::types::Type::Any);
    ctx.object_super_home_stack.push(id);
    id
}

pub(super) fn finish(
    ctx: &mut LoweringContext,
    body: &mut Vec<Stmt>,
    home: Option<u32>,
    is_static: bool,
) {
    let value = home.map(|_| home_of_current_class(ctx, is_static));
    bind(ctx, body, home, value);
}

/// [`finish`] for a static block: its `this` is the class.
pub(super) fn finish_static_block(
    ctx: &mut LoweringContext,
    body: &mut Vec<Stmt>,
    home: Option<u32>,
) {
    bind(ctx, body, home, Some(Expr::This));
}

fn bind(ctx: &mut LoweringContext, body: &mut Vec<Stmt>, home: Option<u32>, value: Option<Expr>) {
    let Some(id) = home else {
        return;
    };
    assert_eq!(ctx.object_super_home_stack.pop(), Some(id));
    body.insert(
        0,
        Stmt::Let {
            lexical: false,
            byte_offset: 0, /*HPOS*/
            id,
            name: HOME.into(),
            ty: crate::types::Type::Any,
            mutable: false,
            init: value,
        },
    );
}
