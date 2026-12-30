//! A function's `prototype` object and its methods.

use crate::r#gen::{Fx, Gen};
use crate::gen_expr::properties::stores::StoreOwner;
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// Reads and writes of a function's `prototype`.
    pub(in crate::gen_expr) fn expr_function_proto(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::SetFunctionPrototype { func, proto, .. } => {
                let f = self.expr(fx, func);
                let p = self.expr(fx, proto);
                let a = self.m.atom("prototype");
                self.store(
                    fx,
                    f,
                    Key::Named(a),
                    p,
                    "fn.prototype=".into(),
                    StoreOwner {
                        owner: None,
                        birth: false,
                    },
                );
                // An assignment evaluates to its right-hand side.
                p
            }
            Expr::RegisterPrototypeMethod {
                class_name,
                method_name,
                value,
            } => {
                let v = self.expr(fx, value);
                let publish = |g: &mut Self| match g.resolve_class_name(mi, class_name) {
                    Some(tm) => {
                        let p = g.m.tok(TokKind::Proto(tm));
                        let a = g.m.atom(method_name);
                        let f = g.m.field(p, a);
                        g.m.edge(v, f);
                    }
                    None => g.send_to_sink(v, "method registered on an unresolved class"),
                };
                #[cfg(test)]
                self.packet_class_effect(
                    mi,
                    class_name,
                    crate::summary::packet::ClassAction::PrototypeMethod {
                        key: method_name.clone(),
                        value: v,
                    },
                    publish,
                );
                #[cfg(not(test))]
                publish(self);
                v
            }
            Expr::RegisterFunctionPrototypeMethod {
                func,
                method_name,
                value,
            } => {
                let f = self.expr(fx, func);
                let v = self.expr(fx, value);
                let pa = self.m.atom("prototype");
                let proto = self.load(f, Key::Named(pa));
                let a = self.m.atom(method_name);
                self.store(
                    fx,
                    proto,
                    Key::Named(a),
                    v,
                    "fn.prototype.m=".into(),
                    StoreOwner {
                        owner: None,
                        birth: false,
                    },
                );
                v
            }
            Expr::GetFunctionPrototypeMethod { func, method_name } => {
                let f = self.expr(fx, func);
                let pa = self.m.atom("prototype");
                let proto = self.load(f, Key::Named(pa));
                let a = self.m.atom(method_name);
                self.load(proto, Key::Named(a))
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_function_proto"
            ),
        }
    }
}
