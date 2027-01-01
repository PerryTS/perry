//! Rule FORIN-SAMEKEY: the every-key run of `D[k] = S[k]` in `for (k in S)`.
//!
//! Each iteration binds `k` to one String key K (ECMA-262 14.7.5.9
//! EnumerateObjectProperties, 14.7.5.10), ToPropertyKey of a String is that
//! String (7.1.19), and the assignment reads S.[[Get]](K) before it stores
//! under the same K (13.15.2): the store is D.K := S.K. So for each value
//! `s` of `S` the copy is by name: every enumerable String key K of `s` and
//! its chain (the keys ENUM3 `enum_key_store` stores under) gets
//! s.[[Get]](K), and the unknown key gets the values `s` and its chain hold
//! under keys no name lists. A value whose keys the ENUM rule does not
//! describe (not `enum_subject` / `enum_link`: ⊤, an array's index keys, a
//! built-in object) keeps the any-key store, of what `S[k]` reads off that
//! value alone.

use super::*;
use crate::model::SameCopy;
use crate::solve::own_read::IdxMode;

impl Model {
    /// FORIN-SAMEKEY `Cons::EnumKeyStore`: on the subject (`from: None`) or
    /// on the prototype node of chain link `from` of subject `c.origin`.
    pub(super) fn forin_copy_store(
        &mut self,
        o: NodeId,
        site: SiteId,
        from: Option<Tok>,
        c: SameCopy,
        toks: crate::delta::Tokens<'_>,
        prim: u16,
    ) {
        if self.path_copy_sabotage && c.key.path_gate.is_some() {
            return;
        }
        // Retain the enumerable key walk (including known __proto__
        // stores) on the original subject. When a path can change, its
        // new value need not enumerate the key at all. The ordinary arm
        // then reads the same name on the new receiver.
        if c.key.path_gate.is_some() && !c.key.enumerable {
            self.forin_path_copy(o, site, c, toks, prim);
            return;
        }
        // A primitive subject: what the read takes off its ToObject'ed value.
        if from.is_none() && prim & !(prim::NULL | prim::UNDEF) != 0 {
            let v = self.node_l("forin-copy-prim");
            self.idx_load_prim(c.idx, prim, c.key.shape, c.key.enumerable, v, None);
            self.forin_copy_any(o, v, site, c);
        }
        for &t in toks {
            let s = c.origin.unwrap_or(t);
            let covered = match from {
                None => self.enum_subject(t),
                Some(f) => t != TOP && self.enum_link(f, t) && !self.index_keys(t),
            };
            if !covered {
                let v = self.forin_copy_link_read(s, t, c);
                self.forin_copy_any(o, v, site, c);
                // Index keys leave the enumeration of an array or a typed
                // array open, as the subject or as a link of its chain
                // (14.7.5.9). Its own named fields and its prototype still
                // supply concrete keys.
                if !self.enum_obj(t) && !self.is_elem_array(t) && !self.enum_typed_array(t) {
                    continue;
                }
            }
            if !self
                .forin_copy_done
                .insert((s, t, o, site, c.key.part, self.forin_run_key(c)))
            {
                continue;
            }
            let c = SameCopy {
                origin: Some(s),
                ..c
            };
            self.forin_copies.entry(t).or_default().push((o, site, c));
            let star = self.atom(crate::STAR_KEY);
            if self
                .accessor_keys
                .get(&t)
                .is_some_and(|ks| ks.contains(&star))
            {
                let v = self.forin_copy_link_read(s, t, c);
                self.forin_copy_any(o, v, site, c);
            }
            let names = match self.forin_run_key(c) {
                Some(a) => [a, star]
                    .into_iter()
                    .filter(|&a| self.fields.contains_key(&(t, a)))
                    .collect(),
                None => self.field_keys.get(&t).cloned().unwrap_or_default(),
            };
            for a in names {
                if self.nodes[self.fields[&(t, a)] as usize].enum_key() {
                    self.forin_copy_named(t, o, site, c, a);
                }
            }
            // Keys no name lists: the values `t` holds under them.
            let w = self.enum_key_watch(t);
            let w = self.forin_run_part(s, t, w, c);
            self.forin_copy_any(o, w, site, c);
            if !self.enum_obj(t) {
                let w = self.node_l("enum-key-top-written");
                builtins::enum_top_written_any(self, t, w);
                let w = self.forin_run_part(s, t, w, c);
                self.forin_copy_any(o, w, site, c);
            }
            let up = self.proto_node(t);
            self.cons(up, Cons::enum_key_store(o, w, site, Some(t), Some(c)));
        }
    }

    /// The own enumerable keys of `t` include indices whose values are its
    /// elements (ECMA-262 10.4.2, 10.4.4, 10.4.5.7): an Array, an arguments
    /// object or a typed array.
    fn index_keys(&self, t: Tok) -> bool {
        self.enum_typed_array(t)
            || self.tmpl_of(t).is_some_and(|tm| {
                matches!(
                    self.tmpls[tm as usize].kind,
                    TmplKind::Arr { .. } | TmplKind::Args { .. }
                )
            })
    }

    /// The copy on `site` stores `v`, a read of any key, under any key of `o`.
    pub(super) fn forin_copy_any(&mut self, o: NodeId, v: NodeId, site: SiteId, c: SameCopy) {
        let v = self.forin_self_part(v, c);
        let Some(&key) = self.key_nodes.get(&c.idx) else {
            return self.enum_key_any(o, v, site);
        };
        // The run binds one key: so does the store.
        if self.enum_named_stores.insert((o, v, site, key)) {
            self.cons(
                o,
                Cons::Store {
                    key: Key::Named(key),
                    src: v,
                    site,
                    region: self.thrown,
                },
            );
        }
    }

    /// Rule R-FORIN-SELF where the run's key node `n` names key `a` (a run
    /// per key, or a shared run over listed keys): the handed-back part of
    /// `X[k] = f(.., X[k], ..)` is X.a := X.a on each subject alone, as for
    /// an unlisted key. `src` is the call's whole result, joined over the
    /// subjects (and, in a shared run, over its keys): stored under `a` it
    /// would give every subject what another one holds. `false`: `site` has
    /// no such copy, the caller stores `src` under `a`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn forin_self_named(
        &mut self,
        n: NodeId,
        a: Atom,
        subj: NodeId,
        o: NodeId,
        src: NodeId,
        site: SiteId,
        copy: Option<crate::model::SameKey>,
    ) -> bool {
        let Some(key) = copy else {
            return false;
        };
        if subj == NO_NODE || !self.enum_self_sites.contains(&site) {
            return false;
        }
        let idx = match self.key_nodes.contains_key(&n) {
            true => n,
            false => self.forin_self_key(a),
        };
        let c = SameCopy {
            idx,
            key,
            origin: None,
        };
        self.cons(subj, Cons::enum_key_store(o, src, site, None, Some(c)));
        true
    }

    /// Of `w`, values link `t` holds under keys no name lists, those the run
    /// of copy `c` can read: all, or in a run of one key what `t` holds
    /// under that key.
    fn forin_run_part(&mut self, s: Tok, t: Tok, w: NodeId, c: SameCopy) -> NodeId {
        if self.forin_run_key(c).is_none() {
            return w;
        }
        let part = self.forin_copy_link_read(s, t, c);
        self.forin_self_meet(w, part)
    }

    /// The values of `v` that are in `part` too.
    fn forin_self_meet(&mut self, v: NodeId, part: NodeId) -> NodeId {
        if let Some(&dst) = self.forin_self_met.get(&(v, part)) {
            return dst;
        }
        let dst = self.node_l("forin-self-met");
        self.forin_self_met.insert((v, part), dst);
        self.cons(part, Cons::Meet { arg: v, part, dst });
        dst
    }

    /// The key node that holds `a` alone.
    fn forin_self_key(&mut self, a: Atom) -> NodeId {
        if let Some(&k) = self.forin_self_keys.get(&a) {
            return k;
        }
        let k = self.node_l("forin-self-key");
        self.forin_self_keys.insert(a, k);
        self.key_nodes.insert(k, a);
        let set = self.str_set(&[a]);
        self.add_s(k, &[], prim::STR, set);
        k
    }

    /// Rule R-FORIN-SELF: what copy `c` stores of `v`, the read of a key:
    /// all of it, or the part a callee's narrowed return holds too.
    fn forin_self_part(&mut self, v: NodeId, c: SameCopy) -> NodeId {
        let Some(part) = c.key.part else {
            return v;
        };
        self.forin_self_meet(v, part)
    }

    /// Rule R-FORIN-SELF (`gen/forin_self.rs`): the handed-back part of
    /// `X[k] = f(.., X[k], ..)` in `for (k in X)`: each subject is its own
    /// receiver (`enum_pair_recv`). A value from unmodeled code stores into
    /// every value of `X`.
    pub(super) fn forin_self_copy(
        &mut self,
        o: NodeId,
        site: SiteId,
        c: SameCopy,
        toks: crate::delta::Tokens<'_>,
        prim: u16,
    ) {
        if self.forin_self_sabotage == 2 {
            return;
        }
        let none = || crate::delta::Tokens::Slice(&[]);
        let p = prim & !(prim::NULL | prim::UNDEF);
        if p != 0 {
            let pn = self.enum_pair_prims(p);
            self.forin_copy_store(pn, site, None, c, none(), p);
        }
        for &t in toks {
            let ot = match t == TOP {
                true => o,
                false => self.enum_pair_recv(t),
            };
            self.forin_copy_store(ot, site, None, c, crate::delta::Tokens::Slice(&[t]), 0);
        }
    }

    /// Negative control of R-FORIN-SELF: the enumerable key of `t` after `a`.
    fn next_enum_key(&self, t: Tok, a: Atom) -> Atom {
        let ks: Vec<Atom> = self
            .field_keys
            .get(&t)
            .into_iter()
            .flatten()
            .copied()
            .filter(|&k| self.nodes[self.fields[&(t, k)] as usize].enum_key())
            .collect();
        match ks.iter().position(|&k| k == a) {
            Some(i) => ks[(i + 1) % ks.len()],
            None => a,
        }
    }

    /// The one key the run of copy `c` binds, if it binds one.
    fn forin_run_key(&self, c: SameCopy) -> Option<Atom> {
        self.key_nodes.get(&c.idx).copied()
    }

    /// FORIN-SAMEKEY: enumerable key `a` of link `t` of subject `c.origin`:
    /// `o.a` gets the subject's [[Get]] of `a` (accessors run with the
    /// subject as receiver).
    pub(super) fn forin_copy_named(
        &mut self,
        t: Tok,
        o: NodeId,
        site: SiteId,
        c: SameCopy,
        a: Atom,
    ) {
        if !self.enum_string_key(a) {
            return;
        }
        // A run of one key copies that key; keys no name lists may be it.
        if let Some(k) = self.forin_run_key(c)
            && k != a
            && self.atoms[a as usize] != crate::STAR_KEY
        {
            return;
        }
        let s = c.origin.unwrap_or(t);
        if self.atoms[a as usize] == crate::STAR_KEY {
            let v = self.forin_copy_link_read(s, t, c);
            return self.forin_copy_any(o, v, site, c);
        }
        let read = match self.forin_self_sabotage == 1 && self.enum_pair_of.contains_key(&o) {
            true => self.next_enum_key(t, a),
            false => a,
        };
        // R-FORIN-OWN-GET: `a` is an own enumerable key of the subject
        // itself (link `t == s`). The loop yields a key only while the
        // subject has it (ECMA-262 14.7.5.9 EnumerateObjectProperties), and
        // [[Get]] finds an own property before it looks at the prototype
        // (10.1.8.1 OrdinaryGet step 1-3). So the value copied under `a` is
        // the enumerable read of `a` on `s` (its own field, its accessor,
        // what the program wrote on its chain: `enum_read_key`), never a
        // built-in member of the same name further up (`constructor`,
        // `toString`). `enum_read_key` is the ordinary read again once a
        // delete may have taken a key (`enum_kept`).
        if s == t && c.key.enumerable && self.forin_own_subject(t) && !self.forin_own_get_sabotage {
            let v = match self.forin_copy_own_get.get(&(s, read)) {
                Some(&v) => v,
                None => {
                    let v = self.node_l("forin-copy-own-get");
                    self.forin_copy_own_get.insert((s, read), v);
                    self.enum_read_key(c.idx, s, Key::Named(read), v);
                    v
                }
            };
            let v = self.forin_self_part(v, c);
            if self.enum_named_stores.insert((o, v, site, a)) {
                self.cons(
                    o,
                    Cons::Store {
                        key: Key::Named(a),
                        src: v,
                        site,
                        region: self.thrown,
                    },
                );
            }
            return;
        }
        let v = match self.forin_copy_get.get(&(s, read)) {
            Some(&v) => v,
            None => {
                let v = self.node_l("forin-copy-get");
                self.forin_copy_get.insert((s, read), v);
                self.load_from(s, s, Key::Named(read), v);
                v
            }
        };
        let v = self.forin_self_part(v, c);
        if !self.enum_named_stores.insert((o, v, site, a)) {
            return;
        }
        self.cons(
            o,
            Cons::Store {
                key: Key::Named(a),
                src: v,
                site,
                region: self.thrown,
            },
        );
    }

    /// R-FORIN-OWN-GET: a subject whose own fields describe its own keys
    /// (the subjects the enumerable read of `idx_load_from` covers).
    fn forin_own_subject(&self, t: Tok) -> bool {
        self.enum_own_covered(t)
    }

    /// FORIN-SAMEKEY: the read `S[k]` (`Cons::IdxLoad`) of link `t` alone,
    /// with subject `s` as the receiver.
    fn forin_copy_link_read(&mut self, s: Tok, t: Tok, c: SameCopy) -> NodeId {
        if let Some(&v) = self.forin_copy_read.get(&(s, t, c.idx)) {
            return v;
        }
        let v = self.node_l("forin-copy-read");
        self.forin_copy_read.insert((s, t, c.idx), v);
        self.idx_load_from(
            s,
            c.idx,
            t,
            v,
            c.key.shape,
            IdxMode {
                enumerable: c.key.enumerable,
                kept: false,
            },
        );
        v
    }

    /// In D[k] = P[k] the path P may have changed since enumeration, but
    /// ToPropertyKey receives the same String twice (13.15.2, 7.1.19).
    /// Read each intrinsic member under its own name and pair the remaining
    /// String read with the same exclusion set on the destination.
    fn forin_path_copy(
        &mut self,
        o: NodeId,
        site: SiteId,
        c: SameCopy,
        toks: crate::delta::Tokens<'_>,
        prim: u16,
    ) {
        use crate::builtins::{Family, members};
        let non_null = prim & !(prim::NULL | prim::UNDEF);
        if non_null != 0 {
            self.copy_chain_keys(o, site, None, non_null, members::prim_families(non_null));
        }
        for &s in toks {
            let family = if self.is_arr(s) {
                Family::Array
            } else if builtins::ordinary_box(self, s)
                || self.enum_obj(s) && matches!(self.toks[s as usize], TokKind::Obj(..))
            {
                Family::Object
            } else {
                // In particular a Proxy can return a distinct value on
                // every Get. Keep its original indexed read and effects.
                let v = self.forin_copy_link_read(s, s, c);
                self.enum_key_any(o, v, site);
                continue;
            };
            self.copy_chain_keys(o, site, Some(s), 0, std::iter::once(family));
        }
    }

    fn copy_chain_keys(
        &mut self,
        o: NodeId,
        site: SiteId,
        object: Option<Tok>,
        prim: u16,
        families: impl Iterator<Item = builtins::Family>,
    ) {
        let mut names = Vec::new();
        for f in families {
            for name in builtins::members::chain_names(f).into_iter().flatten() {
                if !Self::proto_link(name) && !name.starts_with("@@") {
                    names.push(name.to_owned());
                }
            }
        }
        names.sort();
        names.dedup();
        let rest = Key::Any(self.except_shape(names.clone()));
        let mut keys: Vec<_> = names
            .iter()
            .map(|name| Key::Named(self.atom(name)))
            .collect();
        keys.push(rest);
        for key in keys {
            let v = self.node_l("forin-path-read");
            match object {
                Some(t) => self.load_from(t, t, key, v),
                None => self.with_b(|m| builtins::prim_load(m, prim, key, v)),
            }
            self.cons(
                o,
                Cons::Store {
                    key,
                    src: v,
                    site,
                    region: self.thrown,
                },
            );
        }
    }
}
