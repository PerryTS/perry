//! The `this` of a summarized call: its token, lookups and escapes.

use super::*;

impl Model {
    /// The `this` term of summarized `f`'s instances, if it has one.
    pub(super) fn has_this_term(&self, f: FnIdx) -> bool {
        self.sum.of.get(&f).is_some_and(|s| s.this != NO_NODE)
    }

    /// `this` of `call` into `f`: the shared node observes it; `f`'s
    /// instance for the call gets the explicit token (the call's own
    /// operand reaches it in `bind_summarized`).
    pub(crate) fn this_into(&mut self, call: CallId, ft: Tok, this_tok: Option<Tok>) {
        if self.act.is_some() {
            let f = self.tok_fn(ft);
            self.activate(f, "this");
        }
        if self.diagnostic.is_some() {
            let f = self.tok_fn(ft);
            self.diagnostic_reach(f, "this", call);
        }
        if !self.sum.ready {
            self.defer(Deferred::This(call, ft, this_tok));
            return;
        }
        let f = self.tok_fn(ft);
        let fthis = self.funcs[f as usize].this;
        match (this_tok, &self.calls[call as usize].this) {
            (Some(x), _) => self.add_tok(fthis, x),
            (None, &ThisArg::Tok(x)) => self.add_tok(fthis, x),
            (None, &ThisArg::Node(n)) => self.edge(n, fthis),
            (None, ThisArg::Undef) => self.add_prim(fthis, prim::UNDEF),
        }
        if !self.has_this_term(f) || self.sum.templates.contains(&call) {
            return;
        }
        // The instance half: each receiver binds its layout's instance.
        match (this_tok, self.calls[call as usize].this.clone()) {
            (Some(x), _) | (None, ThisArg::Tok(x)) => self.bind_layout(call, ft, Some(x), 0),
            (None, ThisArg::Undef) => self.bind_layout(call, ft, None, prim::UNDEF),
            // A call bound through a method lookup gets each receiver from
            // the lookup (`this_calls`).
            (None, ThisArg::Node(_)) if self.relays.contains_key(&call) => {}
            (None, ThisArg::Node(n)) => {
                if self.sum.this_inst.insert((call, ft)) {
                    self.cons(n, Cons::ThisInst { call, ft });
                }
            }
        }
    }

    /// `this` of `f` from a method lookup on receiver `origin`: the shared
    /// node observes it; the instances get the call's receiver operand.
    pub(crate) fn this_lookup(&mut self, ft: Tok, origin: Tok) {
        if !self.sum.ready {
            self.defer(Deferred::ThisTo(ft, origin));
            return;
        }
        let f = self.tok_fn(ft);
        let this = self.funcs[f as usize].this;
        self.add_tok(this, origin);
    }

    /// The node that takes `this` values of `f` no call is behind: every
    /// instance of `f` (and its shared instance, so the effect runs even
    /// if no call ever does) sees them.
    pub(crate) fn this_any(&mut self, ft: Tok) -> NodeId {
        let f = self.tok_fn(ft);
        let fthis = self.funcs[f as usize].this;
        if !self.sum.ready || !self.has_this_term(f) {
            return fthis;
        }
        if let Some(&u) = self.sum.this_any.get(&ft) {
            return u;
        }
        let u = self.node_named("this-any", || format!("this-any({f})"));
        self.sum.this_any.insert(ft, u);
        self.edge(u, fthis);
        // The receiver-less instance runs the effect even if no value does.
        if self.instantiable(ft) {
            self.instance((1, LAY_NONE, ft));
        }
        self.cons(u, Cons::ThisInst { call: NO_NODE, ft });
        u
    }

    /// An instance of `ft` has its outer terms: a closure with outer terms
    /// is instantiated only through a context (the token without one lives
    /// on observation nodes only, which never run effects).
    pub(super) fn instantiable(&self, ft: Tok) -> bool {
        match self.toks[ft as usize] {
            TokKind::Func(f, NO_CTX) => self.sum.of.get(&f).is_some_and(|s| s.outer.is_empty()),
            TokKind::Func(_, _) => true,
            _ => false,
        }
    }

    /// The nodes `this` of function value `ft` reaches its body through:
    /// the shared node, and its instance's when the body is summarized.
    pub(crate) fn this_nodes(&mut self, ft: Tok) -> Vec<NodeId> {
        let f = self.tok_fn(ft);
        let mut dsts = vec![self.funcs[f as usize].this];
        if self.has_this_term(f) {
            let inst = self.instance((2, 0, ft));
            dsts.push(self.sum.insts[inst as usize].this);
        }
        dsts
    }

    pub(crate) fn escape_this(&mut self, ft: Tok, reason: u32) {
        self.diagnostic_entry_begin(ft, reason);
        self.escape_this_run(ft, reason);
        self.diagnostic_entry_end();
    }
    fn escape_this_run(&mut self, ft: Tok, reason: u32) {
        if !self.sum.ready {
            self.defer(Deferred::EscapeThis(ft, reason));
            return;
        }
        let f = self.tok_fn(ft);
        let why = |m: &Self| format!("this of escaped function: {}", m.reasons[reason as usize]);
        let mut dsts = self.this_nodes(ft);
        // The constructor's field initializers run on the same receivers.
        if let Some(fi) = self.funcs[f as usize]
            .ctor_of
            .filter(|&tm| self.tmpls[tm as usize].ctor == Some(f))
            .and_then(|tm| self.tmpls[tm as usize].field_init)
        {
            let fit = self.funcs[fi as usize].token;
            dsts.extend(self.this_nodes(fit));
        }
        // A method or accessor unknown code holds runs on any receiver that
        // code hands it, as a plain function does (owner 11-26: no class
        // family narrowing until a proof exists; no runtime check backs it).
        for d in dsts {
            let bound = crate::family_reach::param_bound(self, reason);
            let sv = self.seed_fn_enter(f);
            self.add_top_bounded(d, bound, why);
            self.seed_fn_leave(sv);
            self.add_prim(d, prim::ALL);
        }
    }
}
