//! Whole-module expression descent for audits that must see every call site.

use super::*;

/// Visit every expression a module can evaluate: top-level code, global
/// initializers, every function and class member (constructor, accessors,
/// static and computed members, instance field initializers, decorators,
/// heritage) and the bodies of nested closures. Each expression is visited before its
/// children.
pub fn module_for_each_expr<'a>(module: &'a Module, f: &mut impl FnMut(&'a Expr)) {
    let f: &mut dyn FnMut(&'a Expr) = f;
    stmts(&module.init, f);
    for global in &module.globals {
        opt(global.init.as_ref(), f);
    }
    for func in &module.functions {
        function(func, f);
    }
    for class in &module.classes {
        class_exprs(class, f);
    }
}

fn class_exprs<'a>(class: &'a Class, f: &mut dyn FnMut(&'a Expr)) {
    opt(class.extends_expr.as_deref(), f);
    decorators(&class.decorators, f);
    // Computed keys and static field initializers are also lowered into
    // statements at the class's position (`lower_decl/static_init.rs`), so
    // only instance field initializers are walked here.
    for field in &class.fields {
        opt(field.init.as_ref(), f);
    }
    let accessors = class.getters.iter().chain(&class.setters).map(|(_, g)| g);
    for func in class
        .constructor
        .iter()
        .chain(&class.methods)
        .chain(&class.static_methods)
        .chain(accessors)
    {
        function(func, f);
    }
    for member in &class.computed_members {
        function(&member.function, f);
    }
}

// Parameter defaults are also lowered into the function body, which is walked.
fn function<'a>(func: &'a Function, f: &mut dyn FnMut(&'a Expr)) {
    decorators(&func.decorators, f);
    for param in &func.params {
        decorators(&param.decorators, f);
    }
    stmts(&func.body, f);
}

fn decorators<'a>(decorators: &'a [Decorator], f: &mut dyn FnMut(&'a Expr)) {
    for decorator in decorators {
        for arg in &decorator.args {
            expr(arg, f);
        }
    }
}

fn stmts<'a>(stmts: &'a [Stmt], f: &mut dyn FnMut(&'a Expr)) {
    for stmt in stmts {
        stmt_any_expr(stmt, &mut |e| {
            expr(e, f);
            false
        });
    }
}

fn opt<'a>(e: Option<&'a Expr>, f: &mut dyn FnMut(&'a Expr)) {
    if let Some(e) = e {
        expr(e, f);
    }
}

fn expr<'a>(e: &'a Expr, f: &mut dyn FnMut(&'a Expr)) {
    f(e);
    // A closure's only `walk_expr_children` children are its parameter
    // defaults, which lowering also places in the body.
    if let Expr::Closure { params, body, .. } = e {
        for param in params {
            decorators(&param.decorators, f);
        }
        stmts(body, f);
        return;
    }
    walk_expr_children(e, &mut |child| expr(child, f));
}
