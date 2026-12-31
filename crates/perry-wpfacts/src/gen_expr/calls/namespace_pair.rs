//! MATHB1B R2: a patched-namespace pair as one call.

use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::Expr;

impl<'a> Gen<'a> {
    /// MATHB1B R2: the namespace pair `NamespacePatched(N) ? N.m(…) :
    /// <intrinsic>` is ONE call of `N.m` with the arguments evaluated once.
    /// The intrinsic arm is walked as the call of the original member: its
    /// node's model is the original's effect (ECMA-262: calling the realm's
    /// own `N.m`), exactly what the call does while nothing replaced the
    /// member. The generic arm is walked as the ordinary member call `N.m(…)`
    /// (the member read, then the call) with the argument nodes the
    /// intrinsic arm evaluated (no argument is walked twice); it binds every
    /// callee the read yields except the original (`Model::call_tok`), so it
    /// adds the ordinary call's effect for exactly the values a write of the
    /// member, of the global binding `N` or of an unknown receiver brings to
    /// the read (stored values, ⊤). The state only grows: the original's
    /// effect is always there, another callee's is added when it arrives.
    pub(crate) fn namespace_pair(
        &mut self,
        fx: &Fx,
        ns: &str,
        generic: &Expr,
        intrinsic: &Expr,
    ) -> NodeId {
        let ns_tok = crate::builtins::ns_by_name(ns);
        let (
            Some(ns_b),
            Expr::Call {
                callee,
                args,
                byte_offset,
                byte_end,
                ..
            },
        ) = (ns_tok, generic)
        else {
            return self.expr_zs(fx, generic);
        };
        let Expr::PropertyGet { property, .. } = callee.as_ref() else {
            return self.expr_zs(fx, generic);
        };
        let prev = self
            .pair_args
            .replace(args.iter().map(|a| (a.clone(), None)).collect());
        let ri = self.expr_zs(fx, intrinsic);
        let got = std::mem::replace(&mut self.pair_args, prev).expect("pair args");
        let a: Vec<NodeId> = got
            .into_iter()
            .zip(args.iter())
            .map(|((_, n), x)| n.map_or_else(|| self.expr_zs(fx, x), |(n, _)| n))
            .collect();
        self.call_lit_arg = args
            .first()
            .and_then(|x| self.const_property_key(fx.module, x))
            .map(|s| self.m.atom(&s));
        let c0 = self.m.calls.len();
        let key = self.m.atom(property);
        // The generic call is registered before it is made: generation solves
        // online, so `call_with` binds the callee read so far inside it, and
        // the skip (`Model::ns_pair_of`) must already see the call there.
        self.m.ns_pair_calls.insert(c0 as CallId, (ns_b, key));
        let rg = self.call_with(
            fx,
            callee,
            a.clone(),
            vec![],
            Some((*byte_offset, *byte_end)),
        );
        let made: Vec<CallId> = (c0..self.m.calls.len())
            .filter(|&c| self.m.calls[c].ret == rg && self.m.calls[c].args == a)
            .map(|c| c as CallId)
            .collect();
        if !made.contains(&(c0 as CallId)) {
            self.m.ns_pair_calls.remove(&(c0 as CallId));
        }
        for c in made {
            self.m.ns_pair_calls.insert(c, (ns_b, key));
        }
        // One source call, one claim (`value_kinds`): the value of the generic
        // arm too, not the intrinsic arm's alone (which is empty when the
        // namespace has no such member and the call reaches one on a
        // replaced prototype). An intrinsic arm that makes no claim at this
        // site (`JSON.parse(x)` lowers to an expression without one) leaves
        // the call without a claim: the generic arm's value alone is not the
        // call's.
        if self.verify_values
            && let Some((offset, key)) = generic.value_site()
            && intrinsic
                .value_site()
                .is_some_and(|s| s == (offset, key.clone()))
        {
            self.value_sites.push((fx.module, offset, key, Some(rg)));
        }
        let out = self.tmp("nspair");
        self.m.edge(ri, out);
        self.m.edge(rg, out);
        self.last_ns_generic = Some(rg);
        out
    }
}
