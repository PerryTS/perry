//! `this` targets, arguments, returns, and spreads.

use super::*;

impl Model {
    pub(in crate::solve::apply) fn apply_args(
        &mut self,
        n: NodeId,
        c: &Cons,
        toks: Tokens<'_>,
        prim: u16,
    ) {
        match *c {
            Cons::ThisTo { origin } => {
                let calls = self
                    .via_calls
                    .get(&(n, origin))
                    .cloned()
                    .unwrap_or_default();
                // FB-RECV-BIND: the receiver joins the function's lookup
                // node once; the calls bind their runs once per (call,
                // function) (`fb_bind_run`), none per receiver.
                let fb = self.fb_bind && !self.unit_mode;
                for &t in toks {
                    // R-THIS-CALLABLE: `this_to` and the instance half do
                    // nothing with an object or a primitive's value.
                    if !self.this_acts_on(t) {
                        self.charge_work(1);
                        continue;
                    }
                    // Each receiver binds every call looked up through
                    // this node: solve work per call.
                    self.charge_work(if fb { 1 } else { calls.len() as u64 });
                    if self.past_work_bound() {
                        break;
                    }
                    self.this_to(t, origin, &calls);
                    if fb {
                        self.fb_lookup_recv(t, origin);
                    } else {
                        self.this_calls(t, origin, &calls);
                    }
                }
            }
            Cons::CallArgs { call } => {
                for &t in toks {
                    self.call_args(call, t);
                }
            }
            Cons::RetInto { call, run } => {
                // The run's result is the call's: its Numbers keep their
                // interval.
                let saved = self.cur_range.replace(self.rg(n));
                self.ret_into(call, run, toks, prim);
                self.cur_range = saved;
            }
            Cons::ArgInto { call, run, i } => self.arg_into(call, run, i, toks),
            Cons::Spread { into, site } => {
                // A primitive source copies no key surely (`null`,
                // `undefined`: none at all).
                if prim != 0 {
                    if let Some(&tm) = self.lit_spread_site.get(&site) {
                        self.spread_source(tm, site, Vec::new());
                    }
                }
                // A String source is ToObject'd (20.1.2.1 step 3.a.i, 13.2.5.5
                // CopyDataProperties): its own enumerable keys are its indices,
                // their values its one-character Strings (10.4.3.5); each
                // target gets a String under an index key.
                if prim & prim::STR != 0
                    && self
                        .idx_done
                        .insert((n, TOP, into, crate::model::IDX_SPREAD_STR))
                {
                    let v = self.node_l("spread-string-chars");
                    self.add_prim(v, prim::STR);
                    let key = self.elem_key();
                    self.cons(
                        into,
                        Cons::Store {
                            key,
                            src: v,
                            site,
                            region: self.thrown,
                        },
                    );
                }
                for &s in toks {
                    self.cons(
                        into,
                        Cons::SpreadFrom {
                            src: s,
                            site,
                            from: n,
                        },
                    );
                }
            }
            Cons::JsonCopy { dst, site, arr, at } => {
                self.json_rt_apply(dst, site, arr, at, toks, prim)
            }
            Cons::SpreadFrom { src, site, from } => {
                for &d in toks {
                    // A copy into an Array (`Object.assign`) may write any
                    // index, past its end too.
                    self.len_event(d, site, false);
                    self.arr_len_top(d);
                    self.spread_into(src, d, site, from);
                }
            }
            Cons::OwnComputedKey { key, val, this } => {
                for &t in toks {
                    if t == TOP {
                        continue;
                    }
                    match key {
                        NO_NODE => self.own_proto_arrive(t, val, this),
                        _ => self.cons(key, Cons::OwnProtoKey { obj: t, val, this }),
                    }
                }
            }
            Cons::OwnProtoKey { obj, val, this } => {
                if self.key_may_be_proto(n) {
                    self.own_proto_arrive(obj, val, this);
                }
            }
            Cons::NativeThis { call, f } => self.native_this(call, f, toks, prim),
            _ => unreachable!(),
        }
    }
}

impl Model {
    /// U8: `t` has an own computed key that may be `"__proto__"`, whose Get
    /// returns `val` (an accessor: what its getter returns called with
    /// `this` = the objects of node `this`). A copy of `t` Gets the key: an
    /// accessor's getter runs with `this` = `t` (`Model::own_getters_read`).
    pub(crate) fn own_proto_arrive(&mut self, t: Tok, val: NodeId, this: NodeId) {
        if this != NO_NODE && self.own_computed.entry(t).or_default().getters.insert(this) {
            let copied = self.assign_into.get(&t).is_some_and(|e| !e.is_empty())
                || self.own_copy_into.get(&t).is_some_and(|e| !e.is_empty());
            if copied {
                self.add_tok(this, t);
            }
        }
        self.own_proto_value(t, val);
    }

    /// U8: `val` flows into what a Get of an own computed key of `t` that
    /// may be `"__proto__"` returns: one node per object (`OwnKeys::proto`),
    /// so each copy of `t` is made once, not once per key or value. An
    /// `Object.assign` copy Sets `"__proto__"` on its target with it
    /// (20.1.2.1 step 3.a.iii.2.b: the setter B.2.2.1.2 runs); U8-OWN: a
    /// spread / rest copy (`OwnCopy::Into`) makes it an own key of its
    /// target with the same values; a props copy (`OwnCopy::Define`)
    /// defines it on its objects with the values its descriptors give.
    fn own_proto_value(&mut self, t: Tok, val: NodeId) {
        let mut work = vec![(t, val)];
        while let Some((t, val)) = work.pop() {
            self.charge_step(1);
            if let Some(pn) = self.own_computed.entry(t).or_default().proto {
                self.edge(val, pn);
                continue;
            }
            let pn = self.node_l("own __proto__ key value");
            self.own_computed.entry(t).or_default().proto = Some(pn);
            self.edge(val, pn);
            let mut copies: Vec<(Tok, SiteId)> = self
                .assign_into
                .get(&t)
                .map(|e| e.iter().copied().collect())
                .unwrap_or_default();
            copies.sort_unstable();
            let mut own: Vec<OwnCopy> = self
                .own_copy_into
                .get(&t)
                .map(|e| e.iter().copied().collect())
                .unwrap_or_default();
            own.sort_unstable();
            self.charge_step((copies.len() + own.len()) as u64);
            let pk = Key::Named(self.atom("__proto__"));
            for (d, site) in copies {
                self.store_into(d, pk.clone(), pn, site);
            }
            for c in own {
                match c {
                    OwnCopy::Into(d) => work.push((d, pn)),
                    OwnCopy::Define { o, got, this } => self.cons(
                        o,
                        Cons::OwnComputedKey {
                            key: NO_NODE,
                            val: got,
                            this,
                        },
                    ),
                }
            }
        }
    }

    /// U8-OWN: a copy of `s` Gets each of its own computed keys: an
    /// accessor's getter runs with `this` = `s` (`Cons::OwnComputedKey`).
    pub(crate) fn own_getters_read(&mut self, s: Tok) {
        let mut this: Vec<NodeId> = self
            .own_computed
            .get(&s)
            .map(|e| e.getters.iter().copied().collect())
            .unwrap_or_default();
        this.sort_unstable();
        self.charge_step(this.len() as u64);
        for n in this {
            self.add_tok(n, s);
        }
    }

    /// U8-OWN: register copy `c` of the own computed keys of `s`, and copy
    /// the ones `s` holds already.
    pub(crate) fn own_copy(&mut self, s: Tok, c: OwnCopy) {
        if s == TOP || !crate::builtins::object_statics::u8own_rule() {
            return;
        }
        self.charge_step(1);
        if !self.own_copy_into.entry(s).or_default().insert(c) {
            return;
        }
        self.own_getters_read(s);
        let Some(pn) = self.own_computed.get(&s).and_then(|e| e.proto) else {
            return;
        };
        match c {
            OwnCopy::Into(d) => self.own_proto_value(d, pn),
            OwnCopy::Define { o, got, this } => self.cons(
                o,
                Cons::OwnComputedKey {
                    key: NO_NODE,
                    val: got,
                    this,
                },
            ),
        }
    }
}
