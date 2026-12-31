//! A call site and its argument lists (spread lists included).

use crate::r#gen::{Fx, Gen};
use crate::model::*;
use perry_hir::{CallArg, Expr};

/// One item of an argument list: a plain argument, a spread, or a hole of
/// an argument array (CreateListFromArrayLike reads it as `undefined`).
#[derive(Clone, Copy)]
pub(crate) enum ArgItem<'e> {
    Plain(&'e Expr),
    Spread(&'e Expr),
    Undef,
}

impl<'a> Gen<'a> {
    pub(crate) fn new_call(
        &mut self,
        this: ThisArg,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
    ) -> (CallId, NodeId) {
        let ret = self.tmp("callret");
        let id = self.m.calls.len() as CallId;
        if let Some(d) = &mut self.diagnostic {
            d.calls.insert(ret, id);
        }
        if let Some(d) = &mut self.m.diagnostic {
            d.source_calls.insert(id);
        }
        let first_arg_fixed = !spread.is_empty() && self.fixed_spreads.as_ref() == Some(&spread);
        let spread_pos = match spread.as_slice() {
            [s] => self.spread_pos_of.get(s).copied(),
            _ => None,
        };
        let own_to = self.forin_self_own_to(id, &args, &spread);
        self.m.calls.push(CallSite {
            arg_list: if spread.is_empty() {
                crate::model::ArgList::Complete
            } else {
                crate::model::ArgList::Projected
            },
            ordered_spreads: spread
                .iter()
                .map(|s| self.spread_operand.get(s).cloned())
                .collect::<Option<Vec<_>>>()
                .unwrap_or_default(),
            first_arg_fixed,
            spread_pos,
            this,
            args,
            spread,
            ret,
            site: id,
            region: self.region(),
            fwd_of: None,
            own_to,
        });
        self.m
            .call_place
            .insert(id, (self.m.cur_fn, self.loop_depth));
        if let Some((f, m)) = self.m.clause
            && self.m.cur_fn == f
        {
            self.m.call_reach.insert(id, m);
        }
        (id, ret)
    }

    pub(crate) fn mcall(
        &mut self,
        recv: NodeId,
        key: Key,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
    ) -> NodeId {
        let (call, ret) = self.new_call(ThisArg::Node(recv), args, spread);
        self.m.cons(recv, Cons::MCall { key, call });
        ret
    }

    pub(crate) fn call_value(
        &mut self,
        callee: NodeId,
        this: ThisArg,
        args: Vec<NodeId>,
        spread: Vec<NodeId>,
    ) -> NodeId {
        let (call, ret) = self.new_call(this, args, spread);
        self.m.cons(callee, Cons::Call { call });
        self.m.idx_self.last_call = Some(call);
        ret
    }

    pub(crate) fn evaluate_all(&mut self, fx: &Fx, es: &[Expr]) -> Vec<NodeId> {
        es.iter().map(|e| self.expr(fx, e)).collect()
    }

    pub(crate) fn call_args(&mut self, fx: &Fx, args: &[CallArg]) -> (Vec<NodeId>, Vec<NodeId>) {
        let items: Vec<ArgItem> = args
            .iter()
            .map(|x| match x {
                CallArg::Expr(e) => ArgItem::Plain(e),
                CallArg::Spread(e) => ArgItem::Spread(e),
            })
            .collect();
        self.arg_items(fx, &items)
    }

    /// The argument list of a call, item by item (`call_args`; the
    /// argument array of `__perry_native_language.apply`).
    pub(crate) fn arg_items(&mut self, fx: &Fx, args: &[ArgItem]) -> (Vec<NodeId>, Vec<NodeId>) {
        let mut a = Vec::new();
        let mut s = Vec::new();
        let spreads = args
            .iter()
            .filter(|x| matches!(x, ArgItem::Spread(_)))
            .count();
        let last_spread = spreads == 1 && matches!(args.last(), Some(ArgItem::Spread(_)));
        for arg in args {
            match *arg {
                ArgItem::Plain(e) => a.push(self.expr(fx, e)),
                ArgItem::Undef => a.push(self.prim_node(prim::UNDEF)),
                ArgItem::Spread(e) => {
                    // The argument list of a spread (CreateListFromIterable,
                    // ECMA-262 13.3.8.1): what iterating `v` yields, as the
                    // elements of a list. A call site's spread entry is read
                    // at its elements, whatever made it.
                    let v = self.expr(fx, e);
                    let tm = self.new_arr_birth(fx.module, "spread-args", true, false);
                    let t = self.m.tok(TokKind::Obj(tm, NO_CTX));
                    let fa = self.m.field_any(t);
                    let it = self.iterate(v);
                    self.m.edge(it, fa);
                    let sn = self.tok_node(t);
                    if last_spread {
                        let sp = self.spread_pos_args(tm, v, a.len() as u32);
                        self.spread_pos_of.insert(sn, sp);
                    }
                    let literal = self.m.arr_lit_elems.get(&v).cloned();
                    self.spread_operand.insert(
                        sn,
                        crate::model::SpreadOperand {
                            before: a.len(),
                            source: v,
                            literal,
                        },
                    );
                    s.push(sn);
                }
            }
        }
        (a, s)
    }

    /// Rule SPREAD-POS: the one spread of a call, its last argument, after
    /// `fixed` plain arguments (`Model::spread_pos_bind`): the call's nodes
    /// for the tokens of `v` it reads by index (`Cons::SpreadPosSrc`) and
    /// for what iterating every other value of `v` yields
    /// (`Cons::SpreadOther`). Nodes of this body, not fields of the
    /// `spread-args` List `tm`: a summary maps them per run like the
    /// arguments (`SpreadPosArgs`).
    fn spread_pos_args(
        &mut self,
        tm: TmplId,
        v: NodeId,
        fixed: u32,
    ) -> crate::model::SpreadPosArgs {
        let src = self.tmp("spread-pos-src");
        self.m.cons(v, Cons::SpreadPosSrc { dst: src });
        let other = self.tmp("spread-other");
        self.m.cons(v, Cons::SpreadOther { dst: other });
        let joined = self.iterate(other);
        crate::model::SpreadPosArgs {
            fixed,
            tm,
            src,
            joined,
        }
    }
}
