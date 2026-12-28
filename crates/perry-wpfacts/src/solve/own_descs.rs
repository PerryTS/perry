//! Rule R-DESCS-KEYED: `Object.getOwnPropertyDescriptors(o)` (ECMA-262
//! 20.1.2.9) makes a fresh ordinary object and, for each own key p of o
//! (steps 4.a-c), the own enumerable property p holding
//! FromPropertyDescriptor(o.[[GetOwnProperty]](p)): the descriptor of p and
//! of no other key.
//!
//! For each object `t` of `o` whose own names are known (`proto_own_keys`,
//! the names of rule PK and the symbols beside them) the result is a map of
//! its own, one object per (result birth, `t`), whose field p holds the
//! descriptor of `t`'s p alone. Any other value of `o` (⊤, a Proxy, a
//! String, a class constructor, an object whose names are not known) is
//! read by the merged descriptor the birth site makes, under every key of
//! the map the birth site makes, as without the rule.
//!
//! The names are read when the worklist is empty (`settle_own_descs`), so
//! which object takes which form does not depend on the order the solve
//! runs in. They only grow: a name found later gets its field then, and an
//! object whose names stop being known joins the merged form; its map stays
//! beside it. A listed name may be absent at the call (one defined after
//! it): the list is a superset of the map's keys, and a read of a field is
//! never taken for a present key.

use crate::model::*;

/// One `Cons::OwnDescs` applied to one object.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct DescsUse {
    /// The object described.
    pub of: Tok,
    /// The node holding the map the birth site makes.
    pub map: NodeId,
    /// The objects of the merged descriptor.
    pub rest: NodeId,
    pub dst: NodeId,
}

impl Model {
    /// `Cons::OwnDescs` on a node holding `toks` and primitives `p`.
    pub(super) fn own_descs(
        &mut self,
        toks: &[Tok],
        p: u16,
        map: NodeId,
        rest: NodeId,
        dst: NodeId,
    ) {
        // 20.1.2.9 step 1, ToObject: `undefined` and `null` throw.
        let p = p & !(prim::UNDEF | prim::NULL);
        if p != 0 {
            self.add_prim(rest, p);
            self.edge(map, dst);
        }
        for &of in toks {
            let u = DescsUse { of, map, rest, dst };
            if self.desckey_sabotage || self.proto_own_keys(of).is_none() {
                self.own_descs_merged(u);
            } else if self.own_descs_seen.insert(u) {
                self.own_descs_on.push(u);
            }
        }
    }

    /// `u.of` is described by the merged descriptor.
    fn own_descs_merged(&mut self, u: DescsUse) {
        self.add_tok(u.rest, u.of);
        self.edge(u.map, u.dst);
    }

    /// Once the worklist is empty: the names each described object has now.
    /// True when one gave a new field, or is no longer known.
    pub(super) fn settle_own_descs(&mut self) -> bool {
        if !self.sum.ready || self.own_descs_on.is_empty() {
            return false;
        }
        let uses = self.own_descs_on.clone();
        let names: Vec<Option<Vec<Atom>>> =
            uses.iter().map(|u| self.proto_own_keys(u.of)).collect();
        let mut more = false;
        for (u, names) in uses.iter().zip(&names) {
            match names {
                None => {
                    self.own_descs_on.retain(|x| x != u);
                    self.own_descs_merged(*u);
                    more = true;
                }
                Some(names) => {
                    for base in self.nodes[u.map as usize].pts.to_sorted() {
                        more |= self.descs_fields(base, *u, names);
                    }
                }
            }
        }
        more
    }

    /// The map of `u.of` born at `base` has a field per name.
    fn descs_fields(&mut self, base: Tok, u: DescsUse, names: &[Atom]) -> bool {
        let Some(m) = self.descs_tok(base, u.of, None) else {
            // Only the site's own map stands in `u.map`.
            self.own_descs_merged(u);
            return false;
        };
        self.descs_maps.insert(m, u.of);
        let mut more = self.descs_given.insert((m, u.dst));
        if more {
            self.add_tok(u.dst, m);
        }
        for &p in names {
            // 6.2.6.4 FromPropertyDescriptor: `enumerable` is the
            // property's own attribute.
            let hidden = self.member_hidden(u.of, p);
            if !self.descs_done.insert((m, p)) {
                if !hidden && self.descs_hidden.remove(&(m, p)) {
                    let d = self
                        .descs_tok(base, u.of, Some(p))
                        .expect("the map's birth gave a token");
                    let a = self.atom("enumerable");
                    let f = self.field(d, a);
                    self.add_prim(f, prim::BOOL);
                    more = true;
                }
                continue;
            }
            more = true;
            // The wrong-fact control: the map lacks its accessors.
            if self.desckey_wrong && self.accessor_atoms.contains(&p) {
                continue;
            }
            let d = self
                .descs_tok(base, u.of, Some(p))
                .expect("the map's birth gave a token");
            let reads = self.descs_reads(u.of, p);
            for (name, src) in ["value", "get", "set"].into_iter().zip(reads) {
                let a = self.atom(name);
                let f = self.field(d, a);
                self.add_prim(f, prim::UNDEF);
                self.edge(src, f);
            }
            for name in ["writable", "enumerable", "configurable"] {
                let a = self.atom(name);
                let f = self.field(d, a);
                let v = match hidden && name == "enumerable" {
                    true => prim::FALSE,
                    false => prim::BOOL,
                };
                self.add_prim(f, v);
            }
            if hidden {
                self.descs_hidden.insert((m, p));
            }
            let f = self.field(m, p);
            self.add_tok(f, d);
        }
        more
    }

    /// The map of object `of` born at `base` (`key` none), or its descriptor
    /// of `key`: a template per (birth site, object, key), in the birth's
    /// context.
    fn descs_tok(&mut self, base: Tok, of: Tok, key: Option<Atom>) -> Option<Tok> {
        let TokKind::Obj(tm, ctx) = self.toks.get(base as usize)? else {
            return None;
        };
        let (tm, ctx) = (*tm, *ctx);
        let nt = match self.descs_tmpls.get(&(tm, of, key)) {
            Some(&nt) => nt,
            None => {
                let mut t = self.tmpls[tm as usize].clone();
                let TmplKind::BObj { what, .. } = &mut t.kind else {
                    return None;
                };
                let of_name = self.tok_name(of);
                t.display = match key {
                    None => format!("{}~{of_name}", t.display),
                    Some(k) => format!("{}~{of_name}.{}", t.display, self.atoms[k as usize]),
                };
                if key.is_some() {
                    *what = "descriptor";
                }
                t.named_writes = false;
                let nt = self.tmpls.len() as TmplId;
                self.tmpls.push(t);
                self.descs_tmpls.insert((tm, of, key), nt);
                nt
            }
        };
        Some(self.tok(TokKind::Obj(nt, ctx)))
    }

    /// The value, getter and setter of `of`'s own property `p`
    /// (10.1.5.1 OrdinaryGetOwnProperty), now and later.
    fn descs_reads(&mut self, of: Tok, p: Atom) -> [NodeId; 3] {
        if let Some(&r) = self.descs_read.get(&(of, p)) {
            return r;
        }
        let o = self.node_l("descriptors-of");
        self.add_tok(o, of);
        let fields = std::array::from_fn(|_| self.node_l("descriptors-read"));
        self.cons(
            o,
            Cons::OwnDescriptor {
                key: Some(Key::Named(p)),
                fields,
            },
        );
        self.descs_read.insert((of, p), fields);
        fields
    }

    /// The enumerable String keys of map `t` (`descs_maps`) and, for a
    /// for-in, of its chain: its names (each own property is made by
    /// CreateDataPropertyOrThrow, 20.1.2.9 step 4.c: enumerable) and the
    /// keys the program wrote on it. `None` when it escaped, is HARD, was
    /// written under a key no name lists (`unlisted`), holds an accessor of
    /// an unknown key or a key a solver rule made, or its chain may give a
    /// for-in another key.
    pub(crate) fn descs_enum_keys(
        &self,
        t: Tok,
        own_only: bool,
        unlisted: bool,
    ) -> Option<Vec<Atom>> {
        if self.is_escaped(t) || self.hard.contains_key(&t) || unlisted {
            return None;
        }
        // 14.7.5.9 EnumerateObjectProperties also visits the chain, which
        // is %Object.prototype% unless the program gave another.
        let born_chain = self.proto_node.get(&t).is_none_or(|&pn| {
            let nd = &self.nodes[pn as usize];
            nd.prim == 0
                && nd.pts.to_sorted().iter().all(|&p| {
                    self.collapsed_end(t, p)
                        || matches!(self.toks[p as usize], TokKind::ObjectProto)
                })
        });
        if !own_only && (!born_chain || self.object_proto_written()) {
            return None;
        }
        let written = self.field_keys.get(&t).into_iter().flatten().filter(|&&a| {
            self.fields
                .get(&(t, a))
                .is_some_and(|&n| self.nodes[n as usize].enum_key())
        });
        let acc = self.accessor_keys.get(&t).into_iter().flatten();
        let mut keys: Vec<Atom> = Vec::new();
        for &a in written.chain(acc) {
            let name = self.atoms[a as usize].as_str();
            if name == "__proto__"
                || name == crate::STAR_KEY
                || self.spelled_atoms.is_some_and(|n| a as usize >= n)
            {
                return None;
            }
            if !name.starts_with(crate::builtins::WK_PREFIX)
                && self.enum_string_key(a)
                && !keys.contains(&a)
            {
                keys.push(a);
            }
        }
        Some(keys)
    }
}
