//! Branches of a CommonJS source that cannot run in this build, so that a
//! `require('./dev')` held only by them is not collected.
//!
//! The branch itself is still compiled, and tests what the build put there. So
//! a branch counts as dead only when that same input decides it: the parsed
//! defines, applied to the syntax tree as the compiler applies them; the
//! `process.env` literals of `perry.define`; the target's `process.platform`.
//! Nothing is assumed about a variable no define sets. Anything not understood
//! keeps every file.

use std::collections::{HashMap, HashSet};

use perry_hir::{CompareOp, LogicalOp};
use perry_parser::defines::Defines;
use swc_ecma_ast as ast;
use swc_ecma_visit::{Visit, VisitWith};

use super::super::env_fold::{eval_compare, eval_logical, Const, Env};
use super::super::DefineValue;

/// The defines of this build.
#[derive(Clone, Copy, Default)]
pub(in crate::commands::compile) struct BranchDefines<'a> {
    /// `--define` and `perry.json`.
    pub(in crate::commands::compile) expressions: Option<&'a Defines>,
    /// `perry.define` in `package.json`.
    pub(in crate::commands::compile) literals: Option<&'a HashMap<String, DefineValue>>,
}

/// What this build knows about the branches of a module.
pub(super) struct BranchEnv<'a> {
    pub(super) defines: BranchDefines<'a>,
    pub(super) platform: Option<&'static str>,
}

impl BranchEnv<'_> {
    /// The specifiers of `calls` that no branch of `module` able to run
    /// requires. Empty when the module can reach a file in another way.
    pub(super) fn dead_specs<'s>(
        &self,
        module: &ast::Module,
        calls: impl Iterator<Item = &'s str>,
    ) -> HashSet<String> {
        let defined = self
            .defines
            .expressions
            .and_then(|defines| defines.apply(module));
        let mut live = LiveRequires {
            branches: self,
            specs: HashSet::new(),
            opaque: false,
        };
        defined.as_ref().unwrap_or(module).visit_with(&mut live);
        if live.opaque {
            return HashSet::new();
        }
        calls
            .filter(|spec| !live.specs.contains(*spec))
            .map(str::to_string)
            .collect()
    }

    /// The branch `test` always takes, or `None` when it can take either.
    fn truthiness(&self, test: &ast::Expr) -> Option<bool> {
        self.eval(test).map(|value| value.truthy())
    }

    fn eval(&self, expr: &ast::Expr) -> Option<Const> {
        match expr {
            ast::Expr::Paren(paren) => self.eval(&paren.expr),
            ast::Expr::Unary(unary) if unary.op == ast::UnaryOp::Bang => self
                .eval(&unary.arg)
                .map(|value| Const::Bool(!value.truthy())),
            ast::Expr::Bin(bin) => {
                let left = self.eval(&bin.left)?;
                let right = || self.eval(&bin.right);
                if let Some(op) = logical_op(bin.op) {
                    return eval_logical(op, left, right);
                }
                eval_compare(compare_op(bin.op)?, &left, &right()?)
            }
            ast::Expr::Member(member) => self.read(member),
            ast::Expr::Ident(name) if name.sym == *"undefined" => Some(Const::Undef),
            ast::Expr::Lit(ast::Lit::Str(s)) => Some(Const::Str(s.value.as_str()?.to_string())),
            ast::Expr::Lit(ast::Lit::Bool(b)) => Some(Const::Bool(b.value)),
            ast::Expr::Lit(ast::Lit::Num(n)) => Some(Const::Num(n.value)),
            ast::Expr::Lit(ast::Lit::Null(_)) => Some(Const::Null),
            _ => None,
        }
    }

    /// `process.platform`, `process.env.NAME` or `process.env['NAME']`, as no
    /// expression define replaced it.
    fn read(&self, member: &ast::MemberExpr) -> Option<Const> {
        let name = property(member)?;
        match member.obj.as_ref() {
            object if is_process(object) && name == "platform" => {
                Some(Const::Str(self.platform?.to_string()))
            }
            ast::Expr::Member(inner)
                if property(inner) == Some("env") && is_process(&inner.obj) =>
            {
                Env {
                    define: self.defines.literals?,
                    is_node_modules: false,
                }
                .lookup(name)
            }
            _ => None,
        }
    }
}

fn is_process(expr: &ast::Expr) -> bool {
    matches!(expr, ast::Expr::Ident(name) if name.sym == *"process")
}

/// Whether a write to `target`, or its `delete`, changes what a test reads:
/// `process.platform`, `process.env`.
fn changes_a_test(target: &ast::MemberExpr) -> bool {
    is_process(&target.obj) && matches!(property(target), None | Some("platform" | "env"))
}

fn property(member: &ast::MemberExpr) -> Option<&str> {
    match &member.prop {
        ast::MemberProp::Ident(name) => Some(name.sym.as_ref()),
        ast::MemberProp::Computed(key) => match key.expr.as_ref() {
            ast::Expr::Lit(ast::Lit::Str(name)) => name.value.as_str(),
            _ => None,
        },
        ast::MemberProp::PrivateName(_) => None,
    }
}

fn logical_op(op: ast::BinaryOp) -> Option<LogicalOp> {
    Some(match op {
        ast::BinaryOp::LogicalAnd => LogicalOp::And,
        ast::BinaryOp::LogicalOr => LogicalOp::Or,
        ast::BinaryOp::NullishCoalescing => LogicalOp::Coalesce,
        _ => return None,
    })
}

fn compare_op(op: ast::BinaryOp) -> Option<CompareOp> {
    Some(match op {
        ast::BinaryOp::EqEqEq => CompareOp::Eq,
        ast::BinaryOp::NotEqEq => CompareOp::Ne,
        ast::BinaryOp::EqEq => CompareOp::LooseEq,
        ast::BinaryOp::NotEq => CompareOp::LooseNe,
        _ => return None,
    })
}

/// The specifiers of the `require('<literal>')` calls that can run.
struct LiveRequires<'a> {
    branches: &'a BranchEnv<'a>,
    specs: HashSet<String>,
    /// The module can name a file by something other than such a call
    /// (`const r = require`, `module.require`, `require.resolve`, a computed
    /// argument, `eval`), or can change what a test reads: a file only a dead
    /// call names may still be asked for.
    opaque: bool,
}

/// `specifier` when `call` is `require('<literal>')`.
fn literal_require(call: &ast::CallExpr) -> Option<String> {
    let ast::Callee::Expr(callee) = &call.callee else {
        return None;
    };
    match (callee.as_ref(), call.args.as_slice()) {
        (ast::Expr::Ident(name), [arg]) if name.sym == *"require" && arg.spread.is_none() => {
            match arg.expr.as_ref() {
                ast::Expr::Lit(ast::Lit::Str(spec)) => {
                    Some(spec.value.to_string_lossy().into_owned())
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Names that hand out a loader, whatever they are read from.
fn names_a_loader(name: &str) -> bool {
    matches!(
        name,
        "require" | "createRequire" | "getBuiltinModule" | "mainModule"
    )
}

impl LiveRequires<'_> {
    fn key(&mut self, key: &ast::PropName) {
        self.opaque |= match key {
            ast::PropName::Ident(name) => names_a_loader(name.sym.as_ref()),
            ast::PropName::Str(name) => name.value.as_str().is_none_or(names_a_loader),
            _ => false,
        };
    }
}

impl Visit for LiveRequires<'_> {
    fn visit_call_expr(&mut self, call: &ast::CallExpr) {
        match literal_require(call) {
            Some(spec) => {
                self.specs.insert(spec);
            }
            None => call.visit_children_with(self),
        }
    }

    /// Every name that is not one of the forms the other visits accept: a
    /// binding of it, a value of it.
    fn visit_ident(&mut self, name: &ast::Ident) {
        self.opaque |= names_a_loader(name.sym.as_ref())
            || matches!(
                name.sym.as_ref(),
                "process" | "module" | "eval" | "Function"
            );
    }

    fn visit_binding_ident(&mut self, binding: &ast::BindingIdent) {
        // A test would read this binding, not the global.
        self.opaque |= binding.id.sym == *"undefined";
        binding.visit_children_with(self);
    }

    fn visit_class_decl(&mut self, decl: &ast::ClassDecl) {
        self.opaque |= decl.ident.sym == *"undefined";
        decl.visit_children_with(self);
    }

    fn visit_fn_decl(&mut self, decl: &ast::FnDecl) {
        self.opaque |= decl.ident.sym == *"undefined";
        decl.visit_children_with(self);
    }

    fn visit_unary_expr(&mut self, unary: &ast::UnaryExpr) {
        if unary.op == ast::UnaryOp::Delete {
            if let Some(target) = perry_hir::patched_builtins::member_of(&unary.arg) {
                self.opaque |= changes_a_test(target);
            }
        }
        if unary.op != ast::UnaryOp::TypeOf || !matches!(unary.arg.as_ref(), ast::Expr::Ident(_)) {
            unary.visit_children_with(self);
        }
    }

    fn visit_member_expr(&mut self, member: &ast::MemberExpr) {
        let name = property(member);
        self.opaque |= name.is_some_and(names_a_loader) || name == Some("process");
        // A read of one property of `module` or `process` hands neither out.
        let known = matches!(member.obj.as_ref(), ast::Expr::Ident(object)
            if matches!(object.sym.as_ref(), "module" | "process"))
            && name.is_some();
        if !known {
            member.obj.visit_with(self);
        }
        if let ast::MemberProp::Computed(key) = &member.prop {
            key.expr.visit_with(self);
        }
    }

    fn visit_assign_expr(&mut self, assign: &ast::AssignExpr) {
        if let ast::AssignTarget::Simple(ast::SimpleAssignTarget::Member(target)) = &assign.left {
            self.opaque |= changes_a_test(target);
        }
        assign.visit_children_with(self);
    }

    fn visit_key_value_pat_prop(&mut self, prop: &ast::KeyValuePatProp) {
        self.key(&prop.key);
        prop.visit_children_with(self);
    }

    fn visit_if_stmt(&mut self, stmt: &ast::IfStmt) {
        stmt.test.visit_with(self);
        let taken = self.branches.truthiness(&stmt.test);
        if taken != Some(false) {
            stmt.cons.visit_with(self);
        }
        if taken != Some(true) {
            stmt.alt.visit_with(self);
        }
    }

    fn visit_cond_expr(&mut self, expr: &ast::CondExpr) {
        expr.test.visit_with(self);
        let taken = self.branches.truthiness(&expr.test);
        if taken != Some(false) {
            expr.cons.visit_with(self);
        }
        if taken != Some(true) {
            expr.alt.visit_with(self);
        }
    }

    fn visit_bin_expr(&mut self, expr: &ast::BinExpr) {
        expr.left.visit_with(self);
        let skipped = match expr.op {
            ast::BinaryOp::LogicalAnd => self.branches.truthiness(&expr.left) == Some(false),
            ast::BinaryOp::LogicalOr => self.branches.truthiness(&expr.left) == Some(true),
            _ => false,
        };
        if !skipped {
            expr.right.visit_with(self);
        }
    }
}

#[cfg(test)]
#[path = "dead_branches_tests.rs"]
mod tests;
