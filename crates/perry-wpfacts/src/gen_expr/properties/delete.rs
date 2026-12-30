//! `delete` of a named or computed reference (E7).

use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// `delete`: rule E7 and DEL-KEY.
    pub(in crate::gen_expr) fn expr_delete(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        match e {
            Expr::Delete(target) => {
                // E7: the receiver of the deleted reference (explain: in
                // which function).
                let r = if self.m.explain {
                    let f = self
                        .m
                        .funcs
                        .get(fx.f as usize)
                        .map_or("(no function)", |f| f.name.as_str());
                    let why = format!("E7 delete in {f}");
                    self.m.reason(&why)
                } else {
                    self.m.reason("E7 delete")
                };
                match target.as_ref() {
                    Expr::PropertyGet {
                        object, property, ..
                    } => {
                        let o = self.expr(fx, object);
                        let key = self.m.atom(property);
                        self.m.cons(o, Cons::DeleteKey { key, reason: r });
                    }
                    Expr::IndexGet { object, index, .. }
                    | Expr::RegionOut { object, index, .. } => {
                        // ECMA-262 13.5.1.2: `delete o[k]` evaluates the
                        // reference (13.3.3 EvaluatePropertyAccessWithExpressionKey:
                        // ToPropertyKey of the key value), then deletes.
                        // DEL-KEY: it removes the one own property
                        // ToPropertyKey(k) names (10.1.10 OrdinaryDelete),
                        // decided as the key node grows (`Cons::DeleteKeyed`).
                        let o = self.expr(fx, object);
                        let k = self.key_expr(fx, index, false);
                        self.convert_to_property_key(k);
                        // Rule R-NUM-KEY: a constant key (a Number among
                        // them: its ToString, ECMA-262 6.1.6.1.20) deletes
                        // the one property it names, as `delete o.name`.
                        let name = match self.m.numkey_sabotage {
                            false => self.const_property_key(fx.module, index),
                            true => None,
                        };
                        if let Some(s) = name {
                            let key = self.m.atom(&s);
                            self.m.cons(o, Cons::DeleteKey { key, reason: r });
                            return self.prim_node(prim::BOOL);
                        }
                        let enum_subject = self.enum_delete_subject(fx.module, object, index);
                        self.m.cons(
                            k,
                            Cons::DeleteKeyed {
                                o,
                                reason: r,
                                enum_subject,
                            },
                        );
                        self.m.cons(o, Cons::DeleteIdx { idx: k, reason: r });
                    }
                    other => {
                        let _ = self.expr(fx, other);
                    }
                }
                self.prim_node(prim::BOOL)
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_delete"
            ),
        }
    }
}
