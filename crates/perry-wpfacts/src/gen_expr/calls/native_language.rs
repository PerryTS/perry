//! Rule NL-APPLY: the native-browser lowering's member call
//! `__perry_native_language.apply`.

use super::build::ArgItem;
use crate::model::*;
use crate::r#gen::{Fx, Gen};
use perry_hir::{ArrayElement, Expr};

impl<'a> Gen<'a> {
    /// The operands of `__perry_native_language.apply`: the receiver, the
    /// key and the argument array's elements. perry-hir's native-frontend
    /// host lowering (`lower/native_host.rs` `lower_call`) emits it for a
    /// member call rooted at a host-realm value; codegen lowers it to
    /// `js_reflect_apply(js_dyn_index_get(recv, key), recv, [..args])`.
    pub(crate) fn native_language_apply_operands<'e>(
        module: &str,
        method: &str,
        object: Option<&'e Expr>,
        args: &'e [Expr],
    ) -> Option<(&'e Expr, &'e Expr, &'e [ArrayElement])> {
        if module != "__perry_native_language" || method != "apply" {
            return None;
        }
        match (object, args) {
            (Some(recv), [key, Expr::ArraySpread(elems)]) => Some((recv, key, elems)),
            _ => None,
        }
    }

    /// `__perry_native_language.apply(recv, key, [..args])` is the member
    /// call `recv[key](..args)` (ECMA-262 Call(Get(recv, ToPropertyKey(key)),
    /// recv, CreateListFromArrayLike(args))): the argument array's elements
    /// are the call's argument list, as a spread call's are, with `this` the
    /// receiver. A constant key is the named member call `recv.key(..)`, any
    /// other key the member call whose key values decide the members it may
    /// name (DECISIONS 217). Nothing escapes: the call binds what the
    /// receiver's member is (a program function, a builtin, a host member).
    pub(crate) fn native_language_apply(
        &mut self,
        fx: &Fx,
        recv: &Expr,
        key: &Expr,
        elems: &[ArrayElement],
    ) -> NodeId {
        let o = self.expr(fx, recv);
        let i = self.expr(fx, key);
        self.to_property_key(i);
        let items: Vec<ArgItem> = elems
            .iter()
            .map(|x| match x {
                ArrayElement::Expr(e) => ArgItem::Plain(e),
                ArrayElement::Spread(e) => ArgItem::Spread(e),
                ArrayElement::Hole => ArgItem::Undef,
            })
            .collect();
        // The first argument's constant key, as a member call's
        // (`call_expr`: a tag a host relation maps, `createElement('p')`).
        let lit = match elems.first() {
            Some(ArrayElement::Expr(x)) => self
                .const_property_key(fx.module, x)
                .map(|s| self.m.atom(&s)),
            _ => None,
        };
        let mi = fx.module;
        self.spread_call(fx, &items, |g, a, s| {
            let (call, ret) = g.new_call(ThisArg::Node(o), a, s);
            if let Some(a) = lit {
                g.m.call_lit.insert(call, a);
            }
            match g.read_key(mi, key) {
                Key::Named(a) => {
                    g.m.named_calls.insert(call, (a, o));
                    g.m.cons(
                        o,
                        Cons::MCall {
                            key: Key::Named(a),
                            call,
                        },
                    );
                }
                Key::Any(_) => {
                    let shape = g.key_shape(mi, key);
                    g.m.cons(o, Cons::IdxMCall { idx: i, call, shape });
                }
            }
            ret
        })
    }
}
