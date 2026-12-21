//! The values of a Map, apart from its keys.
//!
//! A collection's contents are one node (`Model::field_any`): `set(k, v)`
//! puts the key and the value there, and every reader (iteration, `keys`,
//! `values`, `entries`, `forEach`, an escape) reads both. That is all a
//! Set needs. For a Map it makes `get` return the keys too: with string
//! keys, `m.get(k)` may be a String, and a field read of the result
//! (`entry.move`) may be the `undefined` a String's missing property reads,
//! however the program guards the miss.
//!
//! `get` reads the Map's **value node** instead (`map_vals`), which holds
//! what `set` stored as a value. That is every value the Map holds only
//! while each write of its contents is a `set` this model runs: the Map is
//! **closed**. A Map is closed from its birth when the program's own
//! `new Map(..)` or `new WeakMap(..)` bears it in this unit (`map_born`;
//! the constructor's values are element "1" of each entry), and it is
//! **opened** for good, its value node then holding all its contents as
//! before, by anything else that may write them:
//! - an escape or a HARD marker (unknown code may call `set`);
//! - a `set` whose arguments are spread (their positions are not known);
//! - a store under a computed key and a copy of another object's
//!   properties into it (no contents by the language, but the runtime's
//!   own helpers store through them: `js_weakmap_set`);
//! - a birth by anything but `new Map(..)` / `new WeakMap(..)`.
//!
//! Every other Map (another unit's, a marker, a subclass instance, a
//! per-unit solve) is never closed. The contents node is
//! unchanged, so no other reader sees a difference.
//!
//! Rule R-MAP-GET-KEY: a closed Map's values are also kept apart per String
//! constant key. Map keys compare by SameValueZero (ECMA-262 24.1.3.6
//! Map.prototype.get, 24.1.3.9 Map.prototype.set): a String key matches only
//! the same String, never a Number, a Symbol or an object. So `set(k, v)`
//! whose `k` may be finitely many String constants stores `v` under each
//! of those keys' value node (`map_key_vals`); a `set` whose key may be any
//! String, and the constructor, store into the Map's **common** node
//! (`map_common`), which flows into every key's node; a key's Numbers,
//! Symbols and objects never match a String key. `get(k)` with such a
//! `k` reads its keys' nodes (and `undefined`); `get` under any other key
//! reads the whole value node, as before. The value node still holds every
//! value, so iteration, `values`, `entries`, `forEach` and an escape are
//! unchanged, and an opened Map's common node takes its whole contents.
//! The key node's constants only grow; each new constant adds an edge, and a
//! key that turns into anything else adds the edge to the common node or
//! from the whole value node (`Cons::MapKeyed`, `map_keyed`). No edge is
//! taken back. Negative control `PERRY_FACTS_SABOTAGE=mapgetkey`: a key's
//! node misses the common node.
//!
//! `PERRY_FACTS_MAP_VALUES=0` turns it off (`get` reads the contents).
//! Probe: one `# map_values` line per Map birth (`probe`).

use super::*;

/// The internal slot holding a Map's keys (`Model::map_keys`).
pub(crate) const MAP_KEYS: &str = "[[MapKeys]]";

/// `PERRY_FACTS_MAP_VALUES=0` (`off`, `false`): `Map.prototype.get` reads
/// the Map's whole contents, its keys included.
pub(crate) fn enabled() -> bool {
    !matches!(
        std::env::var("PERRY_FACTS_MAP_VALUES").as_deref(),
        Ok("0") | Ok("off") | Ok("false")
    )
}

impl Model {
    /// `t` is a Map or a WeakMap: its entries are `[key, value]` pairs, its
    /// values the value node (`map_vals`).
    pub(crate) fn keyed_collection(&self, t: Tok) -> bool {
        matches!(&self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[*tm as usize].kind, TmplKind::BObj { what: "Map" | "WeakMap", .. }))
    }

    /// The program's `new Map(...)` or `new WeakMap(...)` bore `t`. The
    /// first birth of a Map of this unit closes it; the constructor puts
    /// element "1" of each entry of its iterable into the value node
    /// (24.1.1.2 AddEntriesFromIterable).
    pub(crate) fn map_born(&mut self, t: Tok) {
        if !self.map_values {
            return;
        }
        let first = self.map_seen.insert(t);
        let own = match self.toks[t as usize] {
            TokKind::Obj(tm, _) => !self.foreign.contains_key(&tm),
            _ => false,
        };
        if first && own && !self.unit_mode && !self.is_marker(t) && !self.is_escaped(t) {
            self.map_closed.insert(t);
        }
    }

    /// Something other than a modelled `set` may write Map `t`'s contents
    /// from now on: its value node holds all of them.
    pub(crate) fn map_open(&mut self, t: Tok) {
        if self.map_closed.is_empty() || !self.map_closed.remove(&t) {
            return;
        }
        if let Some(&v) = self.map_vals.get(&t) {
            let fa = self.field_any(t);
            self.edge(fa, v);
        }
        let a = self.internal_atom(MAP_KEYS);
        if let Some(&k) = self.fields.get(&(t, a)) {
            let fa = self.field_any(t);
            self.edge(fa, k);
        }
        // R-MAP-GET-KEY: every key's node reads the whole contents again.
        if let Some(&c) = self.map_common.get(&t) {
            let v = self.map_vals(t);
            self.edge(v, c);
        }
    }

    /// Rule R-MAP-GET-KEY: what a closed Map `t` holds under a key that no
    /// String constant names, and what its constructor stored: every key's
    /// node reads it. Of a Map that is not closed, all its contents.
    pub(crate) fn map_common(&mut self, t: Tok) -> NodeId {
        if let Some(&n) = self.map_common.get(&t) {
            return n;
        }
        let n = self.node_named("map-common", || format!("map-common({t})"));
        self.map_common.insert(t, n);
        if !self.map_closed.contains(&t) {
            let v = self.map_vals(t);
            self.edge(v, n);
        }
        n
    }

    /// Rule R-MAP-GET-KEY: the values a closed Map `t` may hold under the
    /// String key `a`: what `set` stored under a key that may be `a`, and
    /// the common node (`map_common`).
    pub(crate) fn map_key_vals(&mut self, t: Tok, a: Atom) -> NodeId {
        if let Some(&n) = self.map_key_vals.get(&(t, a)) {
            return n;
        }
        let n = self.node_named("map-key-vals", || format!("map-key-vals({t},{a})"));
        self.map_key_vals.insert((t, a), n);
        if !self.map_get_key_sabotage {
            let c = self.map_common(t);
            self.edge(c, n);
        }
        n
    }

    /// `Cons::MapKeyed` on key node `n` of a `set` (`get` false: `node` is
    /// the value) or a `get` (`node` the result) of closed Map `t`. Only a
    /// String key matches a String key (SameValueZero): the String part of
    /// the key decides. Its finitely many String constants (no solver
    /// spelling: a prefix, suffix, infix or exclusion entry names a shape,
    /// not itself) store under or read each constant's node; any String
    /// stores into the common node. A `set` under a key that holds no
    /// String stores nowhere else: no String `get` can find its value. A
    /// `get` whose key may be anything but those constants (any String, a
    /// Number, an object) reads the whole value node. An empty key waits.
    /// Each edge once (`map_keyed_done`).
    pub(crate) fn map_keyed(&mut self, n: NodeId, t: Tok, node: NodeId, get: bool) {
        let kn = &self.nodes[n as usize];
        if kn.prim == 0 && kn.pts.is_empty() {
            return;
        }
        let only_str = kn.prim == prim::STR && kn.pts.is_empty();
        let strs = kn.strs;
        let atoms = match kn.prim & prim::STR != 0 {
            false => Some(Vec::new()),
            true if strs & !crate::model::STRS_RUN < crate::model::STRS_SET0 => None,
            true => {
                let atoms = self.flat_atoms(strs);
                let named = atoms
                    .iter()
                    .all(|&a| !self.atom_is_mark(a) && self.atoms[a as usize] != crate::STAR_KEY);
                named.then_some(atoms)
            }
        };
        match (atoms, get) {
            (Some(ks), false) => {
                for a in ks {
                    if self.map_keyed_done.insert((n, t, node, a)) {
                        let kv = self.map_key_vals(t, a);
                        self.edge(node, kv);
                    }
                }
            }
            (Some(ks), true) if only_str => {
                for a in ks {
                    if self.map_keyed_done.insert((n, t, node, a)) {
                        let kv = self.map_key_vals(t, a);
                        self.edge(kv, node);
                    }
                }
            }
            (_, true) => {
                if self.map_keyed_done.insert((n, t, node, Atom::MAX)) {
                    let v = self.map_vals(t);
                    self.edge(v, node);
                }
            }
            (None, false) => {
                if self.map_keyed_done.insert((n, t, node, Atom::MAX)) {
                    let c = self.map_common(t);
                    self.edge(node, c);
                }
            }
        }
    }

    /// `t.get(k)` of a Map or WeakMap, its result `dst` (`undefined` aside):
    /// the whole value node, or per String constant of `k` while `t` is a
    /// closed Map (R-MAP-GET-KEY, `Cons::MapKeyed`).
    pub(crate) fn map_get(&mut self, t: Tok, key: Option<NodeId>, dst: NodeId) {
        match key {
            Some(k) if self.map_values && self.map_closed.contains(&t) => {
                self.cons(
                    k,
                    Cons::MapKeyed {
                        t,
                        node: dst,
                        get: true,
                    },
                );
            }
            _ => {
                let v = self.map_vals(t);
                self.edge(v, dst);
            }
        }
    }

    /// The keys of Map `t` apart from its values (an internal slot field,
    /// `MAP_KEYS`): what `set` and the constructor store as a key while the
    /// Map is closed, all its contents once it is open. Index 0 of its
    /// entry pairs (24.1.5.1).
    pub(crate) fn map_keys(&mut self, t: Tok) -> NodeId {
        if !self.map_values {
            return self.field_any(t);
        }
        let a = self.internal_atom(MAP_KEYS);
        let fresh = !self.fields.contains_key(&(t, a));
        let n = self.field(t, a);
        if fresh && !self.map_closed.contains(&t) {
            let fa = self.field_any(t);
            self.edge(fa, n);
        }
        n
    }

    /// What `get` of collection `t` reads: the value node of a Map, which
    /// is all its contents unless the Map is closed.
    pub(crate) fn map_vals(&mut self, t: Tok) -> NodeId {
        if !self.map_values {
            return self.field_any(t);
        }
        if let Some(&n) = self.map_vals.get(&t) {
            return n;
        }
        let n = self.node_named("map-vals", || format!("map-vals({t})"));
        self.map_vals.insert(t, n);
        if !self.map_closed.contains(&t) {
            let fa = self.field_any(t);
            self.edge(fa, n);
        }
        n
    }

    /// `t.set(args...)` of a Map: the second argument is the value
    /// (`undefined` when absent). Spread arguments may land anywhere.
    /// Negative control `PERRY_FACTS_SABOTAGE=mapvals`: the key is taken
    /// for the value.
    pub(crate) fn map_set(&mut self, t: Tok, args: &[NodeId], spread: bool) {
        if !self.map_values {
            return;
        }
        if spread {
            self.map_open(t);
            return;
        }
        let k = self.map_keys(t);
        match args.first() {
            Some(&a) => self.edge(a, k),
            None => self.add_prim(k, prim::UNDEF),
        }
        let v = self.map_vals(t);
        let at = if self.map_values_sabotage { 0 } else { 1 };
        match args.get(at) {
            Some(&a) => self.edge(a, v),
            None => self.add_prim(v, prim::UNDEF),
        }
        // R-MAP-GET-KEY: the value under its key's constants, or in the
        // common node. An absent value is `undefined`, which every `get`
        // returns anyway; an absent key comes with an absent value.
        if let (Some(&k), Some(&a)) = (args.first(), args.get(at)) {
            if self.map_closed.contains(&t) {
                self.cons(
                    k,
                    Cons::MapKeyed {
                        t,
                        node: a,
                        get: false,
                    },
                );
            }
        }
    }

    /// The probe (`PERRY_FACTS_DUMP`): one `# map_values` line per Map the
    /// program's `new Map` bore: whether it is still closed, and what its
    /// value node and its contents node hold (`prims` as the prim bits,
    /// `toks` the number of object tokens).
    pub(crate) fn map_values_probe(&self) -> Vec<String> {
        if !self.map_values {
            return Vec::new();
        }
        let mut seen: Vec<Tok> = self.map_seen.iter().copied().collect();
        seen.sort_unstable();
        let side = |n: Option<&NodeId>| match n {
            Some(&n) => {
                let d = &self.nodes[n as usize];
                format!("prims=0x{:x} toks={}", d.prim, d.pts.len())
            }
            None => "none".to_string(),
        };
        seen.into_iter()
            .map(|t| {
                let name = match self.toks[t as usize] {
                    TokKind::Obj(tm, _) => self.tmpls[tm as usize].display.clone(),
                    _ => String::new(),
                };
                format!(
                    "# map_values map={} tok={t} closed={} values=({}) contents=({})",
                    name.replace(' ', "_"),
                    self.map_closed.contains(&t) as u8,
                    side(self.map_vals.get(&t)),
                    side(self.field_any.get(&t)),
                )
            })
            .collect()
    }
}
