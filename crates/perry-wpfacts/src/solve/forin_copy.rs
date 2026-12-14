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
        // A primitive subject: what the read takes off its ToObject'ed value.
        if from.is_none() && prim & !(prim::NULL | prim::UNDEF) != 0 {
            let v = self.node_l("forin-copy-prim");
            self.idx_load_prim(c.idx, prim, c.key.shape, c.key.enumerable, v);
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
            self.cons(
                up,
                Cons::EnumKeyStore {
                    o,
                    src: w,
                    site,
                    from: Some(t),
                    copy: Some(c),
                },
            );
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

    /// FORIN-SAMEKEY: the read `S[k]` (`Cons::IdxLoad`) of link `t` alone,
    /// with subject `s` as the receiver.
    fn forin_copy_link_read(&mut self, s: Tok, t: Tok, c: SameCopy) -> NodeId {
        if let Some(&v) = self.forin_copy_read.get(&(s, t, c.idx)) {
            return v;
        }
        let v = self.node_l("forin-copy-read");
        self.forin_copy_read.insert((s, t, c.idx), v);
        self.idx_load_from(s, c.idx, t, v, c.key.shape, c.key.enumerable, false);
        v
    }
}
