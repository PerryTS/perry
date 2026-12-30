//! A class's value, its static members and its enum members.

use crate::r#gen::{Fx, Gen};
use crate::gen_expr::properties::stores::StoreOwner;
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// Class values, static fields and calls, enum members.
    pub(in crate::gen_expr) fn expr_class_static(&mut self, fx: &Fx, e: &Expr) -> NodeId {
        let mi = fx.module;
        match e {
            Expr::ClassRef(name) => self.class_value(mi, name),
            Expr::EnumMember {
                enum_name,
                member_name,
            } => {
                let p = self.enum_member_prim(mi, enum_name, member_name);
                self.prim_node(p)
            }
            Expr::StaticFieldGet {
                class_name,
                field_name,
            } => {
                let c = self.class_value(mi, class_name);
                let a = self.static_field_atom(mi, class_name, field_name);
                self.load(c, Key::Named(a))
            }
            Expr::StaticFieldSet {
                class_name,
                field_name,
                value,
                ..
            } => {
                let c = self.class_value(mi, class_name);
                let v = self.expr(fx, value);
                let a = self.static_field_atom(mi, class_name, field_name);
                self.store(
                    fx,
                    c,
                    Key::Named(a),
                    v,
                    format!("static.{field_name}"),
                    StoreOwner {
                        owner: None,
                        birth: false,
                    },
                );
                v
            }
            Expr::ClassStaticSymbolSet {
                class_name,
                key,
                value,
            }
            | Expr::RegisterClassStaticSymbol {
                class_name,
                key_expr: key,
                value_expr: value,
            } => {
                let c = self.class_value(mi, class_name);
                let _ = self.expr(fx, key);
                let v = self.expr(fx, value);
                self.store(
                    fx,
                    c,
                    Key::any(),
                    v,
                    "static[sym]".into(),
                    StoreOwner {
                        owner: None,
                        birth: false,
                    },
                );
                v
            }
            Expr::StaticMethodCall {
                class_name,
                method_name,
                args,
                ..
            } => {
                let c = self.class_value(mi, class_name);
                let a = self.evaluate_all(fx, args);
                let k = self.m.atom(method_name);
                let c = self.callee_gate(fx, c);
                self.mcall(c, Key::Named(k), a, vec![])
            }
            _ => unreachable!(
                "internal compiler error: expr_inner routed another variant to expr_class_static"
            ),
        }
    }
}
