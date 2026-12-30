//! The native-browser lowering's direct and spread member calls.

use super::build::ArgItem;
use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::{ArrayElement, Expr};

impl<'a> Gen<'a> {
    /// The native-frontend member call keeps its receiver and key. Plain
    /// arguments are passed in place; apply carries the spread argument list.
    pub(crate) fn native_language_member_call(
        &mut self,
        fx: &Fx,
        module: &str,
        method: &str,
        object: Option<&Expr>,
        args: &[Expr],
    ) -> Option<NodeId> {
        if module != "__perry_native_language" {
            return None;
        }
        let recv = object?;
        let (key, args) = args.split_first()?;
        let items: Vec<ArgItem> = match (method, args) {
            #[cfg(feature = "native-frontend-host")]
            ("call", plain) => plain.iter().map(ArgItem::Plain).collect(),
            ("apply", [Expr::ArraySpread(elems)]) => elems
                .iter()
                .map(|x| match x {
                    ArrayElement::Expr(e) => ArgItem::Plain(e),
                    ArrayElement::Spread(e) => ArgItem::Spread(e),
                    ArrayElement::Hole => ArgItem::Undef,
                })
                .collect(),
            _ => return None,
        };
        let o = self.expr(fx, recv);
        let i = self.expr(fx, key);
        self.convert_to_property_key(i);
        // The first argument's constant key, as a member call's
        // (`call_expr`: a tag a host relation maps, `createElement('p')`).
        let lit = match items.first() {
            Some(ArgItem::Plain(x)) => self
                .const_property_key(fx.module, x)
                .map(|s| self.m.atom(&s)),
            _ => None,
        };
        let mi = fx.module;
        Some(self.spread_call(fx, &items, |g, a, s| {
            let (call, ret) = g.new_call(ThisArg::Node(o), a, s);
            if let Some(a) = lit {
                g.m.call_lit.insert(call, a);
            }
            match g.read_key(mi, key) {
                Key::Named(a) => {
                    g.m.named_calls.insert(call, (a, o));
                    let at = g.callee_gate(fx, o);
                    g.m.cons(
                        at,
                        Cons::MCall {
                            key: Key::Named(a),
                            call,
                        },
                    );
                }
                Key::Any(_) => {
                    let shape = g.key_shape(mi, key);
                    let at = g.callee_gate(fx, o);
                    g.m.cons(
                        at,
                        Cons::IdxMCall {
                            idx: i,
                            call,
                            shape,
                        },
                    );
                }
            }
            ret
        }))
    }
}
