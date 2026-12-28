//! Rule R-SHARED-RELAY (reads): receivers that hold the same interned set
//! of objects and are read under one key share the own-field edges of the
//! read.
//!
//! A read `o.k` / `o[k]` is applied once per object of its receiver
//! (ECMA-262 13.3.2.1, 10.1.8 [[Get]]). For an ordinary program object the
//! own part of that application is one copy edge, own field -> read
//! (`load_from`). Many receiver nodes hold the same set (the instances of
//! a call-heavy function all see one family of objects), and each of them
//! registers that edge for every object of the set: readers x objects
//! registrations, each sending the field's whole set again. The relay
//! keeps the sources once: the name (set, key) gets a node X, the reader
//! that makes it sends each own field into X, and a reader's use is the
//! single edge X -> read.
//!
//! INVARIANT (why no fact changes). Only the copy edge own field -> read
//! goes through X; everything else of the read (`undefined` of an absent
//! key, the presence records, the chain's values, accessors with the
//! receiver as `this` and the reader's throw region, the keyed
//! bookkeeping) runs per object and per reader as before.
//! - X is frozen when it is made: its sources are the own fields the
//!   making reader's application named (`Model::load_relay_srcs`). The
//!   application may cover the receiver's whole set or the part of it
//!   that arrived last: X is whatever that application read.
//! - A later reader applies the read to its objects as always. Each own
//!   edge it is about to make from a source of X is confirmed instead (the
//!   edge source -> X exists). The reader takes X -> read only when every
//!   source of X is its own: confirmed in this application, or the plain
//!   copy edge source -> read exists already (an earlier application of
//!   this reader made it). So X adds no source the reader does not have. A
//!   source that is not in X is read directly.
//! - A reader that cannot take X makes the confirmed edges directly; when
//!   its application covered the whole set, the name is retired.
//! - An object that reaches a reader later is applied then: under the
//!   grown set's name, with its own confirmation, or directly.
//! - A copy edge carries what its source gets later, so X hands later
//!   growth of every field to every reader, as the direct edges do.
//!
//! Relay objects are the store relay's (`relay_tok`). A read inside a
//! clause or an inert body, an observation node, an edge that carries a
//! clause's reach mask and the `__proto__` key are always direct.
//! `PERRY_FACTS_SABOTAGE=loadrelay`: off, every read is direct.
//! Negative controls: `loadrelay-noconfirm` (the set is left out of the
//! name and a reader takes X unconfirmed), `loadrelay-nocheck` (the set is
//! left out of the name and the sources a reader did not confirm are not
//! looked at), `loadrelay-nolate` (a source that is not in X is left out),
//! `loadrelay-noclause` (clauses and reach masks are not looked at),
//! `loadrelay-held` (the relay is an ordinary node, `Model::relay_node`).

use super::*;
use crate::model::{LoadRelay, LoadRelayFire, LoadRelayUse};

impl Model {
    /// Opens the relay scope of one application of a read rule (receiver
    /// node `n`, new tokens `toks`, read node `dst`). Returns the scope it
    /// replaces, for `load_relay_end`.
    pub(crate) fn load_relay_begin(
        &mut self,
        n: NodeId,
        dst: NodeId,
        toks: Tokens<'_>,
    ) -> Option<LoadRelayFire> {
        let outer = self.load_relay_fire.take();
        if self.load_relay_sabotage == 1
            || toks.len() < 2
            || self.aborted
            || self.work_exceeded()
            || self.load_relay_clause()
            || self.gen_inert(self.cur_fn)
            || self.nodes[n as usize].obs
            || self.nodes[dst as usize].obs
        {
            return outer;
        }
        let Some(set) = self.nodes[n as usize].pts.set_id() else {
            return outer;
        };
        let whole = toks.len() == self.nodes[n as usize].pts.len();
        self.load_relay_fire = Some(LoadRelayFire {
            set: if matches!(self.load_relay_sabotage, 2 | 3) {
                0
            } else {
                set
            },
            dst,
            whole,
            hint: 0,
            keys: Vec::new(),
        });
        outer
    }

    /// Closes the scope: a relay this application made gets its name, a
    /// reader whose own sources include every source of a relay takes it.
    pub(crate) fn load_relay_end(&mut self, outer: Option<LoadRelayFire>) {
        let Some(fire) = std::mem::replace(&mut self.load_relay_fire, outer) else {
            return;
        };
        let dst = fire.dst;
        for u in fire.keys {
            if u.x == NO_NODE {
                continue;
            }
            let name = (fire.set, u.key);
            let mut seen = u.seen;
            seen.sort_unstable();
            seen.dedup();
            if u.make {
                self.load_relays.insert(
                    name,
                    LoadRelay::Made {
                        x: u.x,
                        n: seen.len() as u32,
                    },
                );
                self.load_relay_srcs.insert(u.x, seen);
                self.load_relay_made += 1;
                self.load_relay_uses += 1;
                self.edge(u.x, dst);
                continue;
            }
            // R-WORK: the probes are the work.
            self.charge_step(1);
            if self.nodes[u.x as usize].succ.contains(&dst) {
                // The reader has X already: a confirmed source is there.
                continue;
            }
            let mut own = seen.len() as u32 == u.n || matches!(self.load_relay_sabotage, 2 | 3);
            if !own {
                let srcs = self.load_relay_srcs.remove(&u.x).unwrap_or_default();
                self.charge_step(srcs.len().saturating_sub(seen.len()) as u64);
                own = srcs.iter().all(|s| {
                    seen.binary_search(s).is_ok()
                        || (self.nodes[*s as usize].succ.contains(&dst)
                            && !self.load_relay_masked(*s, dst))
                });
                self.load_relay_srcs.insert(u.x, srcs);
            }
            if own {
                self.load_relay_uses += 1;
                self.load_relay_part_uses += !fire.whole as u64;
                self.edge(u.x, dst);
            } else {
                if fire.whole {
                    self.load_relays.insert(name, LoadRelay::Never);
                }
                for s in seen {
                    self.edge(s, dst);
                }
            }
        }
    }

    /// The own-field edge `src` -> `dst` of the read of `key` on object `t`
    /// (receiver `origin`): through the relay of the open scope, or direct.
    pub(crate) fn load_relay_edge(
        &mut self,
        origin: Tok,
        t: Tok,
        key: Key,
        src: NodeId,
        dst: NodeId,
    ) {
        if !self.load_relay_own(origin, t, key, src, dst) {
            self.edge(src, dst);
        }
    }

    /// Generation is inside a clause of a switch (`Model::clause`): what it
    /// makes is that clause's runs'.
    fn load_relay_clause(&self) -> bool {
        self.clause.is_some() && self.load_relay_sabotage != 5
    }

    /// The edge `src` -> `dst` carries a clause's reach mask: it is not
    /// every run's.
    fn load_relay_masked(&self, src: NodeId, dst: NodeId) -> bool {
        !self.edge_reach.is_empty()
            && self.edge_reach.contains_key(&(src, dst))
            && self.load_relay_sabotage != 5
    }

    fn load_relay_own(&mut self, origin: Tok, t: Tok, key: Key, src: NodeId, dst: NodeId) -> bool {
        match self.load_relay_fire.as_ref() {
            Some(f) if f.dst == dst && origin == t => {}
            _ => return false,
        }
        if self.nodes[src as usize].obs
            || self.load_relay_clause()
            || self.gen_inert(self.cur_fn)
            || self.is_proto_key(key)
            || !self.relay_tok(t)
            || self.load_relay_masked(src, dst)
        {
            return false;
        }
        let Some(mut f) = self.load_relay_fire.take() else {
            return false;
        };
        // The keys of one application come in the same order for each of
        // its objects.
        let next = if f.hint + 1 < f.keys.len() {
            f.hint + 1
        } else {
            0
        };
        let i = match f.keys.get(next) {
            Some(u) if u.key == key => next,
            _ => match f.keys.iter().position(|u| u.key == key) {
                Some(i) => i,
                None => {
                    let name = (f.set, key);
                    let (x, make, n) = match self.load_relays.get(&name) {
                        // The first application of a name is direct: most
                        // names are applied once.
                        None => {
                            self.load_relays.insert(name, LoadRelay::First);
                            (NO_NODE, false, 0)
                        }
                        Some(LoadRelay::Never) => (NO_NODE, false, 0),
                        Some(LoadRelay::First) => (
                            self.relay_node("load-relay", self.load_relay_sabotage == 6),
                            true,
                            0,
                        ),
                        Some(&LoadRelay::Made { x, n }) => (x, false, n),
                    };
                    f.keys.push(LoadRelayUse {
                        key,
                        x,
                        make,
                        n,
                        seen: Vec::new(),
                    });
                    f.keys.len() - 1
                }
            },
        };
        f.hint = i;
        let u = &mut f.keys[i];
        let x = u.x;
        let relayed = if x == NO_NODE {
            false
        } else if u.make {
            u.seen.push(src);
            self.edge(src, x);
            true
        } else {
            // R-WORK: the probe is the work.
            self.charge_step(1);
            let has = self.load_relay_sabotage == 2 || self.nodes[src as usize].succ.contains(&x);
            if has {
                u.seen.push(src);
            }
            has || self.load_relay_sabotage == 4
        };
        self.load_relay_fire = Some(f);
        relayed
    }
}
