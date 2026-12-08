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
            Cons::OwnComputedKey { key, val } => {
                for &t in toks {
                    if t == TOP {
                        continue;
                    }
                    self.own_key_arrive(t, key, val);
                }
            }
            Cons::ProtoKeySet { target, val, site } => {
                if self.key_may_be_proto(n) && self.proto_key_set.insert((n, val, target, site)) {
                    let pk = Key::Named(self.atom("__proto__"));
                    self.store_into(target, pk, val, site);
                }
            }
            Cons::NativeThis { call, f } => self.native_this(call, f, toks, prim),
            _ => unreachable!(),
        }
    }
}

impl Model {
    /// U8: own computed key `(key, val)` of object `t`. Each
    /// `Object.assign` copy of `t` Sets it on its target
    /// (`Cons::ProtoKeySet`); U8-OWN: each own-key copy (`own_copy_into`)
    /// makes it an own key of its target.
    pub(crate) fn own_key_arrive(&mut self, t: Tok, key: NodeId, val: NodeId) {
        let mut work = vec![t];
        while let Some(t) = work.pop() {
            self.charge_step(1);
            if !self.own_computed.entry(t).or_default().insert((key, val)) {
                continue;
            }
            let mut copies: Vec<(Tok, SiteId)> = self
                .assign_into
                .get(&t)
                .map(|e| e.iter().copied().collect())
                .unwrap_or_default();
            copies.sort_unstable();
            self.charge_step(copies.len() as u64);
            for (d, site) in copies {
                self.cons(
                    key,
                    Cons::ProtoKeySet {
                        target: d,
                        val,
                        site,
                    },
                );
            }
            let mut own: Vec<OwnCopy> = self
                .own_copy_into
                .get(&t)
                .map(|e| e.iter().copied().collect())
                .unwrap_or_default();
            own.sort_unstable();
            self.charge_step(own.len() as u64);
            for c in own {
                match c {
                    OwnCopy::Into(d) => work.push(d),
                    OwnCopy::Define(o) => self.own_key_define(o, key, val),
                }
            }
        }
    }

    /// U8-OWN: register copy `c` of the own computed keys of `s`, and copy
    /// the keys `s` holds already.
    pub(crate) fn own_copy(&mut self, s: Tok, c: OwnCopy) {
        if s == TOP || !crate::builtins::object_statics::u8own_rule() {
            return;
        }
        self.charge_step(1);
        if !self.own_copy_into.entry(s).or_default().insert(c) {
            return;
        }
        let mut keys: Vec<(NodeId, NodeId)> = self
            .own_computed
            .get(&s)
            .map(|e| e.iter().copied().collect())
            .unwrap_or_default();
        keys.sort_unstable();
        self.charge_step(keys.len() as u64);
        for (k, v) in keys {
            match c {
                OwnCopy::Into(d) => self.own_key_arrive(d, k, v),
                OwnCopy::Define(o) => self.own_key_define(o, k, v),
            }
        }
    }

    /// U8-OWN: a props object's own computed key `key` with descriptor
    /// `desc` defines `key` on the objects of `o` (20.1.2.3.1 step 5.b):
    /// its Get returns the descriptor's `value`, or what its `get` returns
    /// called on the object (10.1.8.1).
    fn own_key_define(&mut self, o: NodeId, key: NodeId, desc: NodeId) {
        let thrown = self.thrown;
        let [va, ga] = ["value", "get"].map(|a| Key::Named(self.atom(a)));
        let v = self.node_l("u8own-define-value");
        self.cons(
            desc,
            Cons::Load {
                key: va,
                dst: v,
                region: thrown,
            },
        );
        let g = self.node_l("u8own-define-get");
        self.cons(
            desc,
            Cons::Load {
                key: ga,
                dst: g,
                region: thrown,
            },
        );
        self.getter_ret(g, o, v);
        self.cons(o, Cons::OwnComputedKey { key, val: v });
    }
}
