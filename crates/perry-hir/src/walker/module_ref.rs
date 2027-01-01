//! Whole-module expression descent for audits that must see every call site.

use super::*;

/// Visit every expression a module can evaluate: top-level code, global
/// initializers, every function and class member (constructor, accessors,
/// static and computed members, field initializers, parameter defaults,
/// decorators, heritage) and the bodies of nested closures. Each expression is
/// visited before its children. Lowering repeats some expressions (static
/// initializers, computed keys and parameter defaults also appear as
/// statements), so one source call site can be visited more than once.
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

/// The same for one function: decorators, parameters and body.
pub fn function_for_each_expr<'a>(func: &'a Function, f: &mut impl FnMut(&'a Expr)) {
    function(func, f);
}

fn class_exprs<'a>(class: &'a Class, f: &mut dyn FnMut(&'a Expr)) {
    opt(class.extends_expr.as_deref(), f);
    decorators(&class.decorators, f);
    for field in class.fields.iter().chain(&class.static_fields) {
        decorators(&field.decorators, f);
        opt(field.key_expr.as_ref(), f);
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
        expr(&member.key_expr, f);
        function(&member.function, f);
    }
}

fn function<'a>(func: &'a Function, f: &mut dyn FnMut(&'a Expr)) {
    decorators(&func.decorators, f);
    params(&func.params, f);
    stmts(&func.body, f);
}

fn params<'a>(params: &'a [Param], f: &mut dyn FnMut(&'a Expr)) {
    for param in params {
        decorators(&param.decorators, f);
        opt(param.default.as_ref(), f);
    }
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

/// The same for a list of statements.
pub fn stmts_for_each_expr<'a>(list: &'a [Stmt], f: &mut dyn FnMut(&'a Expr)) {
    stmts(list, f);
}

fn opt<'a>(e: Option<&'a Expr>, f: &mut dyn FnMut(&'a Expr)) {
    if let Some(e) = e {
        expr(e, f);
    }
}

fn expr<'a>(e: &'a Expr, f: &mut dyn FnMut(&'a Expr)) {
    f(e);
    // `walk_expr_children` visits closure parameter defaults, not the body.
    if let Expr::Closure { body, .. } = e {
        stmts(body, f);
    }
    walk_expr_children(e, &mut |child| expr(child, f));
}
