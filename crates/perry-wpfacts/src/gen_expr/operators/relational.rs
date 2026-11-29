//! Comparisons, `instanceof` and `in`.

use crate::model::*;
use crate::r#gen::{Fx, Gen};
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// `==` & co., `instanceof` and `in`.
    pub(in crate::gen_expr) fn expr_relational(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::Compare {
                op, left, right, ..
            } => self.compare_expr(fx, op, left, right),
            Expr::InstanceOf { expr, ty, ty_expr } => {
                let lhs = self.expr(fx, expr);
                // The right-hand side is a value: the dynamic type
                // expression, the user class `ty` names (codegen
                // `class_ids`: a local or imported user class, called with
                // its class value), else the global binding `ty` names,
                // which this program site reads (owner 2026-11-24 RTREAD
                // (B): it sees the program's store there).
                // InstanceofOperator runs its `@@hasInstance` (GetMethod)
                // either way.
                let rhs = match ty_expr {
                    Some(t) => Some(self.expr(fx, t)),
                    None => self
                        .instanceof_class(mi, ty)
                        .or_else(|| self.global_binding(ty)),
                };
                if let Some(tv) = rhs {
                    // Symbol.hasInstance is a protocol method, called with
                    // the left-hand side.
                    let r = self.m.reason("Symbol.hasInstance");
                    self.m.cons(
                        tv,
                        Cons::HasInstance {
                            reason: r,
                            arg: lhs,
                        },
                    );
                }
                self.prim_node(prim::BOOL)
            }
            Expr::In { property, object } => {
                let p = self.expr(fx, property);
                self.to_property_key(p);
                // HasProperty on a Proxy runs its `has` trap.
                let o = self.expr(fx, object);
                let (key, idx) = match property.as_ref() {
                    Expr::String(s) => (Key::Named(self.m.atom(s)), NO_NODE),
                    _ => (Key::any(), p),
                };
                // Rule R-IN: the result is what HasProperty may answer
                // for the values of `o` (`Model::has_prop_result`).
                let dst = self.tmp("in");
                self.m.cons(o, Cons::HasProp { key, idx, dst });
                self.raise_on(o);
                dst
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_relational"
            ),
        }
    }
}
