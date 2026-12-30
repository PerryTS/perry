//! Rule R-FORIN-SELF: `X[k] = f(.., X[k], ..)` in `for (k in X)`.
//!
//! ECMA-262 13.15.2 evaluates the target reference (`X`, `k`), then the
//! right side, then PutValue under the same key; ToPropertyKey of the String
//! the loop yields (14.7.5.9, 14.7.5.10) is that String (7.1.19). What `f`
//! hands back of its argument (rule R-RET-OWN, 10.2.1.3) is the value this
//! iteration read from `X` under its key K, so that part of the store is
//! X.K := X.K (rule FORIN-SAMEKEY, on the one object enumerated:
//! `Model::enum_pair_recv`). Only the other results of `f` can put a new
//! value under K.
//!
//! So the call's result is split: its own node keeps the rest
//! (`CallSite::own_to`), the expression's value is the rest and what is
//! handed back, and the store has its rules on one site: the rest under
//! every key the enumeration of the object yields, and the copy. The copy
//! stores what `f` hands back and no more: it runs once a callee hands an
//! `X[k]` back as it is (`own_to`'s control node), and where a callee returns
//! a narrowed read of its parameter it stores the values that are both under
//! K and in that read (`Cons::Meet`, `Model::forin_self_part`). So no key
//! gets a value the plain store of the whole result does not give it.
//!
//! `own_to` is set when the call site is made: generation solves online, so
//! a callee known by then is bound as soon as the call's rule exists.
use crate::r#gen::{Fx, Gen};
use crate::model::{CallId, Cons, NO_NODE, NodeId, SameKey, guard};
use perry_hir::Expr;

/// A call and its bound arguments: position, then the two nodes.
type HandBack = (CallId, Box<[(u32, NodeId, NodeId)]>);

/// The right side being walked.
pub(crate) struct Pending {
    /// The call (`Expr` address), the number of its arguments and those that
    /// are `X[k]`: position, address, node once walked.
    call: usize,
    argc: usize,
    at: Vec<(u32, usize, NodeId)>,
    copy: SameKey,
    /// The call site that hands its arguments back to this expression.
    to: Option<HandBack>,
    /// The call's rest and its whole result, once the call expression's
    /// value is made.
    split: Option<(NodeId, NodeId)>,
}

impl Gen<'_> {
    /// The form: `target[key]`, `target` the never-written local the
    /// innermost for-in enumerates and `key` its key as yielded
    /// (`enum_delete_subject`, asked by the caller), and the right side,
    /// without its dead-zone checks, a plain call with at least one argument
    /// that is literally the enumerable read `target[key]`
    /// (`same_key_copy`).
    pub(crate) fn forin_self_form(
        &mut self,
        fx: &Fx,
        target: &Expr,
        key: &Expr,
        value: &Expr,
    ) -> Option<Pending> {
        let call = perry_hir::tdz_check::without_checks(value);
        let (Expr::Call { args, .. }, Expr::LocalGet(x)) = (call, target) else {
            return None;
        };
        let mut at = Vec::new();
        let mut copy = None;
        for (j, a) in args.iter().enumerate() {
            let (Expr::IndexGet { object, .. } | Expr::RegionOut { object, .. }) = a else {
                continue;
            };
            if !matches!(object.as_ref(), Expr::LocalGet(o) if o == x) {
                continue;
            }
            let mut subject = NO_NODE;
            if let Some(k) = self.same_key_copy(fx, key, a, None, &mut subject)
                && k.path_gate.is_none()
                && k.enumerable
            {
                at.push((j as u32, a as *const Expr as usize, NO_NODE));
                copy = Some(k);
            }
        }
        Some(Pending {
            call: call as *const Expr as usize,
            argc: args.len(),
            at,
            copy: copy?,
            to: None,
            split: None,
        })
    }

    /// Expression `e` is walked to `n`: an argument `X[k]` of the call.
    pub(crate) fn forin_self_arg(&mut self, e: &Expr, n: NodeId) {
        if let Some(p) = &mut self.forin_self {
            for a in &mut p.at {
                if a.1 == e as *const Expr as usize {
                    a.2 = n;
                }
            }
        }
    }

    /// The `own_to` of the call site about to be made with `args`: the
    /// positions of `X[k]` when it is the call of the form. `call` is its id.
    pub(crate) fn forin_self_own_to(
        &mut self,
        call: CallId,
        args: &[NodeId],
        spread: &[NodeId],
    ) -> Option<Box<[(u32, NodeId, NodeId)]>> {
        let p = self.forin_self.as_ref()?;
        if p.to.is_some()
            || p.argc != args.len()
            || !spread.is_empty()
            || !p
                .at
                .iter()
                .all(|&(j, _, n)| n != NO_NODE && args[j as usize] == n)
        {
            return None;
        }
        let at: Vec<u32> = p.at.iter().map(|a| a.0).collect();
        let to: Box<[_]> = at
            .into_iter()
            .map(|j| {
                let live = self.control("ret-own-call");
                (j, live, self.own_value("ret-own-part"))
            })
            .collect();
        self.forin_self.as_mut()?.to = Some((call, to.clone()));
        Some(to)
    }

    /// Call expression `e` is walked to `n`: its value. When the call that
    /// took `own_to` is not what the expression yields, its result gets the
    /// arguments it hands back again, as without the rule.
    pub(crate) fn forin_self_value(&mut self, e: &Expr, n: NodeId) -> NodeId {
        let Some(p) = &self.forin_self else {
            return n;
        };
        if p.call != e as *const Expr as usize {
            return n;
        }
        let Some((c, to)) = p.to.clone() else {
            return n;
        };
        let at: Vec<NodeId> = p.at.iter().map(|a| a.2).collect();
        let ret = self.m.calls[c as usize].ret;
        let full = match ret == n {
            true => {
                let full = self.tmp("callret-full");
                if let Some(p) = &mut self.forin_self {
                    p.split = Some((n, full));
                }
                self.m.own_flow.insert(full);
                self.m.forin_self_full.insert(full);
                if let Some(d) = &mut self.diagnostic {
                    d.calls.insert(full, c);
                }
                self.zs_carrier(n);
                self.m.edge(n, full);
                self.whole_result(n, full);
                full
            }
            false => ret,
        };
        for (&(_, live, part), a) in to.iter().zip(at) {
            self.handed_back((live, part), a, full);
        }
        match ret == n {
            true => full,
            false => n,
        }
    }

    /// The store's rules on `site`, key node `kp`, for right side `v` whose
    /// form is `p`: the rest, and the copy. `false`: no split, or `v` is not
    /// the split call's whole result; the caller stores `v`.
    pub(crate) fn forin_self_store(&mut self, kp: NodeId, p: &Option<Pending>, c: Cons) -> bool {
        let Some(p) = p else { return false };
        let (
            Some((rest, full)),
            Some((_, to)),
            Cons::StoreKeyed {
                o,
                src,
                site,
                subj,
                region,
                ..
            },
        ) = (p.split, &p.to, c)
        else {
            return false;
        };
        if src != full || subj == NO_NODE {
            return false;
        }
        // The subjects once a position is handed back as it is, and once a
        // narrowed read of one is; the values of those reads.
        let [whole, narrowed, part] = [
            "forin-self-subject",
            "forin-self-subject-part",
            "forin-self-part",
        ]
        .map(|l| self.own_value(l));
        for &(_, live, p) in to {
            for (n, test, dst) in [
                (live, guard::NOT_UNDEF, whole),
                (p, guard::NOT_UNDEF, narrowed),
                (p, guard::UNDEF, narrowed),
            ] {
                let from = subj;
                self.m.cons(n, Cons::Guard { test, from, dst });
            }
            self.m.edge(p, part);
        }
        // A key node runs one store rule per source.
        let again = self.own_value("forin-self-again");
        self.m.edge(full, again);
        let met = SameKey {
            path_gate: Some(part),
            ..p.copy
        };
        for (src, subj, copy) in [
            (rest, subj, None),
            (full, whole, Some(p.copy)),
            (again, narrowed, Some(met)),
        ] {
            self.m.cons(
                kp,
                Cons::StoreKeyed {
                    o,
                    src,
                    site,
                    subj,
                    region,
                    copy: copy.into(),
                },
            );
        }
        true
    }
}
