//! `this` and `super` calls, reads and stores.

use crate::r#gen::{Fx, Gen};
use crate::gen_expr::properties::stores::StoreOwner;
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// `this` and the `super` forms.
    pub(in crate::gen_expr) fn expr_this_super(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        match e {
            Expr::This => {
                let n = self
                    .narrowed_read(fx.module, crate::r#gen::narrow::THIS_LOCAL, None)
                    .unwrap_or(fx.this);
                self.region_read(fx, n)
            }
            Expr::ModuleTopThis => fx.this,
            Expr::SuperCall(args, _) => {
                let a = self.evaluate_all(fx, args);
                self.super_ctor(fx, a, vec![])
            }
            Expr::SuperCallSpread(args) => {
                let (a, s) = self.call_args(fx, args);
                self.super_ctor(fx, a, s)
            }
            Expr::SuperMethodCall { method, args } => {
                let a = self.evaluate_all(fx, args);
                self.super_method(fx, method, a, vec![])
            }
            Expr::SuperMethodCallSpread { method, args } => {
                let (a, s) = self.call_args(fx, args);
                self.super_method(fx, method, a, s)
            }
            Expr::SuperPropertyGet { property } => {
                let dst = self.tmp("super.get");
                let a = self.m.atom(property);
                let homes = self.super_homes(fx);
                self.super_access(
                    homes,
                    fx.this,
                    Key::Named(a),
                    ChainAct::Load(dst, self.region()),
                );
                dst
            }
            Expr::SuperPropertySet { key, value, .. } => {
                let k = self.super_key(fx, key);
                let v = self.expr(fx, value);
                self.store(
                    fx,
                    fx.this,
                    k,
                    v,
                    "super.x=".into(),
                    StoreOwner {
                        owner: None,
                        birth: false,
                    },
                );
                let homes = self.super_homes(fx);
                self.super_access(homes, fx.this, k, ChainAct::Store(v, self.region()));
                v
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_this_super"
            ),
        }
    }
}
