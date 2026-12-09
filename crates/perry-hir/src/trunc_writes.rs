//! Truncate the writes of TRUNC-ONLY locals (NXETAG1).
//!
//! The whole-program facts admit a local whose every read is truncated by
//! ToInt32 through an exact `+ - *` path (`perry_wpfacts` `trunc_locals`).
//! Such a program P and the program P' in which every write `L = X` of an
//! admitted local is `L = X | 0` compute the same observable values: in P'
//! the local holds ToInt32 of its P value, and every read only ever sees
//! that residue. This pass turns P into P', the program the facts describe
//! (`I32`, the int32 interval), so codegen reads an ordinary int32 local:
//! the collectors' `| 0` arm proves it and the i32 chain lowers its writes.
//!
//! Every place of the module that can hold a write is visited (the same
//! places the admission walked): the module init, every function and closure
//! body and parameter default, the class members, their field initializers
//! and every decorator argument.

use std::collections::BTreeSet;

use crate::ir::{BinaryOp, Decorator, Expr, Function, Module, Param, Stmt};
use crate::types::LocalId;

/// Make every write of the `locals` of `module` a `| 0`. Returns the number
/// of writes rewritten.
pub fn wrap_trunc_writes(module: &mut Module, locals: &BTreeSet<LocalId>) -> usize {
    if locals.is_empty() {
        return 0;
    }
    let mut w = Wrap { locals, count: 0 };
    w.stmts(&mut module.init);
    for f in &mut module.functions {
        w.function(f);
    }
    for c in &mut module.classes {
        if let Some(e) = &mut c.extends_expr {
            w.expr(e);
        }
        w.decorators(&mut c.decorators);
        for field in c.fields.iter_mut().chain(c.static_fields.iter_mut()) {
            if let Some(e) = &mut field.key_expr {
                w.expr(e);
            }
            if let Some(e) = &mut field.init {
                w.expr(e);
            }
            w.decorators(&mut field.decorators);
        }
        for f in c
            .constructor
            .iter_mut()
            .chain(c.methods.iter_mut())
            .chain(c.getters.iter_mut().map(|(_, f)| f))
            .chain(c.setters.iter_mut().map(|(_, f)| f))
            .chain(c.static_methods.iter_mut())
        {
            w.function(f);
        }
        for cm in &mut c.computed_members {
            w.expr(&mut cm.key_expr);
            w.function(&mut cm.function);
        }
    }
    w.count
}

/// `value | 0`, the ToInt32 of `value` (a Number: the facts proved it).
fn truncated(value: Expr) -> Expr {
    let byte_offset = match &value {
        Expr::Binary { byte_offset, .. } => *byte_offset,
        _ => 0,
    };
    Expr::Binary {
        op: BinaryOp::BitOr,
        left: Box::new(value),
        right: Box::new(Expr::Integer(0)),
        byte_offset,
    }
}

struct Wrap<'a> {
    locals: &'a BTreeSet<LocalId>,
    count: usize,
}

impl Wrap<'_> {
    fn wrap(&mut self, value: &mut Expr) {
        let v = std::mem::replace(value, Expr::Undefined);
        *value = truncated(v);
        self.count += 1;
    }

    fn function(&mut self, f: &mut Function) {
        self.decorators(&mut f.decorators);
        self.params(&mut f.params);
        self.stmts(&mut f.body);
    }

    fn params(&mut self, params: &mut [Param]) {
        for p in params {
            if let Some(d) = &mut p.default {
                self.expr(d);
            }
            self.decorators(&mut p.decorators);
        }
    }

    fn decorators(&mut self, ds: &mut [Decorator]) {
        for d in ds {
            for a in &mut d.args {
                self.expr(a);
            }
        }
    }

    fn stmts(&mut self, ss: &mut [Stmt]) {
        for s in ss {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &mut Stmt) {
        match s {
            Stmt::Let { id, init, .. } => {
                if let Some(e) = init {
                    self.expr(e);
                    if self.locals.contains(id) {
                        self.wrap(e);
                    }
                }
            }
            Stmt::Expr(e) | Stmt::Throw(e) => self.expr(e),
            Stmt::Return(e, _) => {
                if let Some(e) = e {
                    self.expr(e);
                }
            }
            Stmt::If {
                condition,
                then_branch,
                else_branch,
            } => {
                self.expr(condition);
                self.stmts(then_branch);
                if let Some(b) = else_branch {
                    self.stmts(b);
                }
            }
            Stmt::While { condition, body } | Stmt::DoWhile { body, condition } => {
                self.expr(condition);
                self.stmts(body);
            }
            Stmt::For {
                init,
                condition,
                update,
                body,
            } => {
                if let Some(i) = init {
                    self.stmt(i);
                }
                if let Some(c) = condition {
                    self.expr(c);
                }
                if let Some(u) = update {
                    self.expr(u);
                }
                self.stmts(body);
            }
            Stmt::Labeled { body, .. } => self.stmt(body),
            Stmt::Try {
                body,
                catch,
                finally,
                ..
            } => {
                self.stmts(body);
                if let Some(c) = catch {
                    self.stmts(&mut c.body);
                }
                if let Some(f) = finally {
                    self.stmts(f);
                }
            }
            Stmt::Switch {
                discriminant,
                cases,
                ..
            } => {
                self.expr(discriminant);
                for c in cases {
                    if let Some(t) = &mut c.test {
                        self.expr(t);
                    }
                    self.stmts(&mut c.body);
                }
            }
            Stmt::PreallocateBoxes(_)
            | Stmt::PreallocateTdzBoxes(_)
            | Stmt::ReleaseBoxes(_)
            | Stmt::Break
            | Stmt::Continue
            | Stmt::LabeledBreak(_)
            | Stmt::LabeledContinue(_) => {}
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        match e {
            Expr::LocalSet(id, value) => {
                self.expr(value);
                if self.locals.contains(id) {
                    self.wrap(value);
                }
            }
            Expr::Closure { params, body, .. } => {
                self.params(params);
                self.stmts(body);
            }
            _ => crate::walker::walk_expr_children_mut(e, &mut |c| self.expr(c)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_of_the_named_locals_become_or_zero_and_nothing_else_moves() {
        let body = vec![
            Stmt::Let {
                lexical: false,
                id: 1,
                name: "d".into(),
                ty: crate::types::Type::Number,
                mutable: true,
                init: Some(Expr::Integer(0)),
                byte_offset: 0,
            },
            Stmt::Expr(Expr::Sequence(vec![
                Expr::LocalSet(
                    1,
                    Box::new(Expr::Binary {
                        op: BinaryOp::Mul,
                        left: Box::new(Expr::Integer(435)),
                        right: Box::new(Expr::LocalGet(2)),
                        byte_offset: 7,
                    }),
                ),
                Expr::LocalSet(3, Box::new(Expr::LocalGet(1))),
            ])),
        ];
        let mut m = Module {
            init: body,
            ..Module::new("t")
        };
        let n = wrap_trunc_writes(&mut m, &BTreeSet::from([1]));
        assert_eq!(n, 2);
        let text = format!("{:?}", m.init);
        assert!(
            text.contains("init: Some(Binary { op: BitOr, left: Integer(0), right: Integer(0)"),
            "{text}"
        );
        assert!(
            text.contains(
                "LocalSet(1, Binary { op: BitOr, left: Binary { op: Mul, left: Integer(435), right: LocalGet(2), byte_offset: 7 }, right: Integer(0), byte_offset: 7 })"
            ),
            "{text}"
        );
        assert!(text.contains("LocalSet(3, LocalGet(1))"), "{text}");
    }
}
