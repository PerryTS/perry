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
            self.enum_key_any(o, v, site);
        }
        for &t in toks {
            let s = c.origin.unwrap_or(t);
            let covered = match from {
                None => self.enum_subject(t),
                Some(f) => t != TOP && self.enum_link(f, t),
            };
            if !covered {
                let v = self.forin_copy_link_read(s, t, c);
                self.enum_key_any(o, v, site);
                // Index keys leave an array's enumeration open. Its own
                // named fields and its prototype still supply concrete keys.
                if !self.enum_obj(t) && !self.is_elem_array(t) {
                    continue;
                }
            }
            if !self.forin_copy_done.insert((s, t, o, site)) {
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
                self.enum_key_any(o, v, site);
            }
            let names = self.field_keys.get(&t).cloned().unwrap_or_default();
            for a in names {
                if self.nodes[self.fields[&(t, a)] as usize].enum_key() {
                    self.forin_copy_named(t, o, site, c, a);
                }
            }
            // Keys no name lists: the values `t` holds under them.
            let w = self.enum_key_watch(t);
            self.enum_key_any(o, w, site);
            if !self.enum_obj(t) {
                let w = self.node_l("enum-key-top-written");
                builtins::enum_top_written_any(self, t, w);
                self.enum_key_any(o, w, site);
            }
            let up = self.proto_node(t);
            self.cons(up, Cons::enum_key_store(o, w, site, Some(t), Some(c)));
        }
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
        let s = c.origin.unwrap_or(t);
        if self.atoms[a as usize] == crate::STAR_KEY {
            let v = self.forin_copy_link_read(s, t, c);
            return self.enum_key_any(o, v, site);
        }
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
            let v = match self.forin_copy_own_get.get(&(s, a)) {
                Some(&v) => v,
                None => {
                    let v = self.node_l("forin-copy-own-get");
                    self.forin_copy_own_get.insert((s, a), v);
                    self.enum_read_key(c.idx, s, Key::Named(a), v);
                    v
                }
            };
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
        let v = match self.forin_copy_get.get(&(s, a)) {
            Some(&v) => v,
            None => {
                let v = self.node_l("forin-copy-get");
                self.forin_copy_get.insert((s, a), v);
                self.load_from(s, s, Key::Named(a), v);
                v
            }
        };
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
        t != TOP
            && (self.enum_free(t)
                || self.enum_obj(t)
                || builtins::enum_free_instance(self, t)
                || builtins::enum_free_buffer(self, t))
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
