//! The receiver of a module's top level: `this`, `arguments` and `new.target`
//! outside every non-arrow function and class body. A class's `extends` and
//! computed keys are evaluated in the enclosing scope and count.
//!
//! In a CommonJS file that `this` is `module.exports` as the module got it.
//! The wrapper binds it as [`CJS_THIS`] in a file that reads it, and lowering
//! reads that binding, so the wrapper's functions need no receiver.
//!
//! `var __rest = (this && this.__rest) || …` is how TypeScript's output
//! declares each of its helpers, ahead of the module's code. `module.exports`
//! has no property then, so these declarations ask for no binding.

use std::collections::HashSet;

use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

/// The wrapper's binding of a CommonJS file's top-level `this`.
pub const CJS_THIS: &str = "__perry_cjs_this";

#[derive(Default)]
struct Receiver {
    /// Where each `this` starts.
    this: HashSet<u32>,
    /// A class's parent or computed key reads one of them.
    in_class: bool,
    /// `arguments` or `new.target`.
    other: bool,
    /// Depth of non-arrow functions, accessors included, and class bodies.
    depth: u32,
}

impl Visit for Receiver {
    fn visit_ident(&mut self, id: &ast::Ident) {
        if self.depth == 0 && id.sym == *"arguments" {
            self.other = true;
        }
    }
    fn visit_this_expr(&mut self, this: &ast::ThisExpr) {
        if self.depth == 0 {
            self.this.insert(this.span.lo.0);
        }
    }
    fn visit_meta_prop_expr(&mut self, m: &ast::MetaPropExpr) {
        if self.depth == 0 && m.kind == ast::MetaPropKind::NewTarget {
            self.other = true;
        }
    }
    fn visit_function(&mut self, f: &ast::Function) {
        self.depth += 1;
        f.visit_children_with(self);
        self.depth -= 1;
    }
    fn visit_class(&mut self, c: &ast::Class) {
        let before = self.this.len();
        if let Some(s) = &c.super_class {
            s.visit_with(self);
        }
        for member in &c.body {
            let key = match member {
                ast::ClassMember::Method(m) => Some(&m.key),
                ast::ClassMember::ClassProp(p) => Some(&p.key),
                _ => None,
            };
            if let Some(ast::PropName::Computed(k)) = key {
                k.visit_with(self);
            }
        }
        self.in_class |= self.this.len() > before;
        self.depth += 1;
        c.body.visit_with(self);
        self.depth -= 1;
    }
}

fn unparen(mut expr: &ast::Expr) -> &ast::Expr {
    while let ast::Expr::Paren(paren) = expr {
        expr = &paren.expr;
    }
    expr
}

/// Whether `module.exports` has the member from the start.
fn of_object_prototype(name: &str) -> bool {
    (name.starts_with("__") && name.ends_with("__"))
        || matches!(
            name,
            "constructor"
                | "hasOwnProperty"
                | "isPrototypeOf"
                | "propertyIsEnumerable"
                | "toLocaleString"
                | "toString"
                | "valueOf"
        )
}

/// The helper itself in `__name = (this && this.__name) || helper`.
fn helper_probe(var: &ast::VarDeclarator) -> Option<&ast::Expr> {
    let ast::Pat::Ident(name) = &var.name else {
        return None;
    };
    let binary = |expr, op| match unparen(expr) {
        ast::Expr::Bin(bin) if bin.op == op => Some((unparen(&bin.left), &*bin.right)),
        _ => None,
    };
    let (probe, helper) = binary(var.init.as_deref()?, ast::BinaryOp::LogicalOr)?;
    let (this, read) = binary(probe, ast::BinaryOp::LogicalAnd)?;
    let ast::Expr::Member(read) = unparen(read) else {
        return None;
    };
    let ast::MemberProp::Ident(property) = &read.prop else {
        return None;
    };
    (matches!(this, ast::Expr::This(_))
        && matches!(&*read.obj, ast::Expr::This(_))
        && !of_object_prototype(&property.sym)
        && *property.sym == *name.id.sym)
        .then_some(helper)
}

fn receiver(module: &ast::Module) -> Receiver {
    let mut receiver = Receiver::default();
    module.visit_with(&mut receiver);
    receiver
}

/// Whether the top level reads its receiver in any form.
pub fn top_level_receiver_uses(module: &ast::Module) -> bool {
    let receiver = receiver(module);
    receiver.other || !receiver.this.is_empty()
}

/// How a module's top level reads `this`, beside its [`leading_helpers`].
#[derive(Clone, Copy, Debug, Default)]
pub struct TopLevelThis {
    pub read: bool,
    /// A class's parent or computed key is one of the readers.
    pub in_class: bool,
}

pub fn top_level_this(module: &ast::Module) -> TopLevelThis {
    let mut receiver = Receiver::default();
    let mut leading = true;
    for item in &module.body {
        match leading.then(|| leading_helpers(item)).flatten() {
            Some(helpers) => helpers.iter().for_each(|h| h.visit_with(&mut receiver)),
            None => {
                leading = false;
                item.visit_with(&mut receiver);
            }
        }
    }
    TopLevelThis {
        read: !receiver.this.is_empty(),
        in_class: receiver.in_class,
    }
}

/// The helpers that `item` declares, none for a directive. `None` for any
/// other code, behind which `module.exports` may have properties.
fn leading_helpers(item: &ast::ModuleItem) -> Option<Vec<&ast::Expr>> {
    match item {
        ast::ModuleItem::Stmt(ast::Stmt::Expr(e)) if matches!(*e.expr, ast::Expr::Lit(_)) => {
            Some(Vec::new())
        }
        ast::ModuleItem::Stmt(ast::Stmt::Decl(ast::Decl::Var(var))) => {
            var.decls.iter().map(helper_probe).collect()
        }
        _ => None,
    }
}

/// Where the file inside a CommonJS wrap reads its top-level `this`. Empty,
/// without a walk, when the wrapper did not bind it.
pub(super) fn cjs_this_reads(module: &ast::Module) -> HashSet<u32> {
    let mut receiver = Receiver::default();
    let mut top = module.body.iter().filter_map(|item| match item {
        ast::ModuleItem::Stmt(stmt) => Some(stmt),
        ast::ModuleItem::ModuleDecl(_) => None,
    });
    if top.clone().any(binds_this) {
        module.visit_with(&mut receiver);
    } else if let Some(body) = top.find_map(factory_body) {
        if body.stmts.iter().any(binds_this) {
            body.visit_with(&mut receiver);
        }
    }
    receiver.this
}

fn binds_this(stmt: &ast::Stmt) -> bool {
    matches!(stmt, ast::Stmt::Decl(ast::Decl::Var(var))
        if var.decls.iter().any(|d| matches!(&d.name, ast::Pat::Ident(name) if name.id.sym == *CJS_THIS)))
}

/// The body of `__perry_cjs_factory` in `const _cjs = (function () { … })();`.
fn factory_body(stmt: &ast::Stmt) -> Option<&ast::FunctionBody> {
    let ast::Stmt::Decl(ast::Decl::Var(var)) = stmt else {
        return None;
    };
    let ast::Expr::Call(call) = var.decls.first()?.init.as_deref()? else {
        return None;
    };
    let ast::Callee::Expr(callee) = &call.callee else {
        return None;
    };
    let ast::Expr::Fn(wrapper) = unparen(callee) else {
        return None;
    };
    let body = wrapper.function.body.as_ref()?;
    body.stmts.iter().find_map(|stmt| match stmt {
        ast::Stmt::Decl(ast::Decl::Fn(f)) if f.ident.sym == *"__perry_cjs_factory" => {
            f.function.body.as_ref()
        }
        _ => None,
    })
}
