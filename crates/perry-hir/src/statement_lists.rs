//! The statement lists of a module.
use crate::ir::{Expr, Function, Module, Stmt};
use crate::walker::walk_expr_children_mut;

/// Hand `f` every statement list of `module`, an outer list before those in
/// it.
pub(crate) fn each_list(module: &mut Module, f: &mut dyn FnMut(&mut Vec<Stmt>)) {
    let mut pick = Lists(f);
    pick.list(&mut module.init);
    for global in &mut module.globals {
        global.init.iter_mut().for_each(|e| pick.expr(e));
    }
    for f in &mut module.functions {
        pick.function(f);
    }
    for class in &mut module.classes {
        class.extends_expr.iter_mut().for_each(|e| pick.expr(e));
        for field in class.fields.iter_mut().chain(&mut class.static_fields) {
            let exprs = field.key_expr.iter_mut().chain(&mut field.init);
            exprs.for_each(|e| pick.expr(e));
        }
        let accessors = class.getters.iter_mut().chain(&mut class.setters);
        class
            .constructor
            .iter_mut()
            .chain(&mut class.methods)
            .chain(&mut class.static_methods)
            .chain(accessors.map(|(_, f)| f))
            .chain(class.computed_members.iter_mut().map(|m| &mut m.function))
            .for_each(|f| pick.function(f));
    }
}

struct Lists<'a>(&'a mut dyn FnMut(&mut Vec<Stmt>));

impl Lists<'_> {
    fn function(&mut self, f: &mut Function) {
        for p in &mut f.params {
            p.default.iter_mut().for_each(|e| self.expr(e));
        }
        self.list(&mut f.body);
    }

    fn expr(&mut self, e: &mut Expr) {
        if let Expr::Closure { body, .. } = e {
            self.list(body);
        }
        walk_expr_children_mut(e, &mut |c| self.expr(c));
    }

    fn list(&mut self, list: &mut Vec<Stmt>) {
        (self.0)(list);
        list.iter_mut().for_each(|s| self.stmt(s));
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match s {
            Stmt::Let { init: Some(e), .. }
            | Stmt::Expr(e)
            | Stmt::Throw(e)
            | Stmt::Return(Some(e), _) => self.expr(e),
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition);
                self.list(then_branch);
                else_branch.iter_mut().for_each(|b| self.list(b));
            }
            Stmt::While { condition, body } | Stmt::DoWhile { condition, body } => {
                self.expr(condition);
                self.list(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                init.iter_mut().for_each(|s| self.stmt(s));
                condition.iter_mut().for_each(|e| self.expr(e));
                update.iter_mut().for_each(|e| self.expr(e));
                self.list(body);
            }
            Stmt::Labeled { body, .. } => self.stmt(body),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.list(body);
                catch.iter_mut().for_each(|c| self.list(&mut c.body));
                finally.iter_mut().for_each(|b| self.list(b));
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant);
                for case in cases {
                    case.test.iter_mut().for_each(|e| self.expr(e));
                    self.list(&mut case.body);
                }
            }
            _ => {}
        }
    }
}
