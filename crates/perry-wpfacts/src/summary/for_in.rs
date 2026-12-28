//! For-in bodies of summarized functions run over the keys of the iterated value.

use super::*;

impl Model {
    /// Run for-in body `ft` (through template call `call`) over the iterated
    /// value `t` (FVA 4.3b): once per key of a literal whose enumerable keys
    /// are known (`for_in_keys`), each run's key parameter holding its one
    /// key, else once with every key. Each iteration binds one key and
    /// `t[k]` in it reads that key only (ECMA-262 14.7.5.6
    /// ForIn/OfBodyEvaluation, 14.7.5.9 EnumerateObjectProperties), so the
    /// per-key runs are the loop's whole effect on `t`.
    pub(crate) fn for_in_tok(&mut self, call: CallId, ft: Tok, t: Tok, list: KeyList) {
        if self.act.is_some() {
            let f = self.tok_fn(ft);
            self.activate(f, "for-in");
        }
        if !self.sum.ready {
            self.defer(Deferred::ForIn(call, ft, t, list));
            return;
        }
        let f = self.tok_fn(ft);
        let runs = self.summarized(f) && self.instantiable(ft);
        let Some(keys) = self.for_in_keys(f, t, list) else {
            if for_in_diag() {
                self.for_in_diag_why(f, ft, t);
            }
            let refl = list == KeyList::OwnNames || self.reflective_box(t);
            return self.for_in_every_key(call, ft, refl);
        };
        if !runs {
            self.for_in_named_run(call, ft, &keys);
            self.for_in_named.push((call, ft, t, list));
            return;
        }
        if self
            .for_in_runs_of(call, ft, &keys, list == KeyList::OwnNames)
            .is_some()
        {
            self.for_in_runs.push((call, ft, t, list));
        }
    }

    /// Rule FORIN-KEYS (c): the runs of body `ft` for `keys`. A run per key
    /// binds one property name (`key_nodes`: `o[k]` in it reads, stores and
    /// defines that one key), so only a name gets one; an entry (a set of
    /// names, rule M3: an Array's element keys, a String's indices) joins
    /// the shared named run (`for_in_named_run`), whose key holds it as a
    /// String set (`o[k]` there reads the keys it spells, rule EXCL-KEY).
    /// As `for_in_key_runs`: `None` when the body ran with every key, else
    /// whether a run was new.
    fn for_in_runs_of(&mut self, call: CallId, ft: Tok, keys: &[Atom], refl: bool) -> Option<bool> {
        let (entries, names): (Vec<Atom>, Vec<Atom>) =
            keys.iter().partition(|&&a| self.atom_is_mark(a));
        let named = !entries.is_empty() && self.for_in_named_run(call, ft, &entries);
        self.for_in_key_runs(call, ft, &names, refl)
            .map(|made| made | named)
    }

    /// Rule FORIN-KEYS (a): body `ft` iterates a primitive of kinds `p`
    /// (no `null` / `undefined`: they run no iteration, ECMA-262 14.7.5.6
    /// step 6.a). The loop walks ToObject of it (14.7.5.6 step 6.b): a
    /// String wrapper's enumerable own keys are its indices (10.4.3.3
    /// [[OwnPropertyKeys]], 10.4.3.1 StringGetOwnProperty: {[[Enumerable]]:
    /// true}; `length` is not enumerable, but is an own name, 20.1.2.10),
    /// the index entry of rule STR-KEYS; a Number, Boolean, BigInt or Symbol
    /// wrapper has no own property (21.1.3, 20.3.3, 21.2.3, 20.4.3:
    /// OrdinaryCreateFromConstructor with an internal slot only). A for-in
    /// (14.7.5.9 EnumerateObjectProperties) also visits the wrapper's chain,
    /// its intrinsic prototype then `%Object.prototype%`, none of whose
    /// built-in members is enumerable (clause 18); a key the program wrote
    /// there (`builtin_chain_written`) is not known: every key. Looked at
    /// again in `settle_for_in` (`for_in_prims`).
    pub(crate) fn for_in_prim(&mut self, call: CallId, ft: Tok, list: KeyList, p: u16) {
        if !self.prim_keys_known(p, list) {
            return self.for_in_every_key(call, ft, list == KeyList::OwnNames);
        }
        if list == KeyList::ForIn && self.for_in_prims_seen.insert((call, ft, p)) {
            self.for_in_prims.push((call, ft, p));
        }
        if p & prim::STR != 0 {
            let mut keys = vec![self.string_index_atom()];
            if list == KeyList::OwnNames {
                keys.push(self.atom("length"));
            }
            self.for_in_named_run(call, ft, &keys);
        }
    }

    /// Rule FORIN-KEYS (a): are the keys a loop of `list` over a primitive
    /// of kinds `p` visits known: kinds the rule describes, and for a
    /// for-in no key the program wrote on their wrappers' chains.
    fn prim_keys_known(&self, p: u16, list: KeyList) -> bool {
        use crate::model::BuiltinNs as B;
        if self.forin_arr_sabotage
            || p & !(prim::STR | prim::NUM | prim::BOOL | prim::BIGINT | prim::SYMBOL) != 0
        {
            return false;
        }
        if list != KeyList::ForIn {
            return true;
        }
        let ns: Vec<B> = [
            (prim::STR, B::String),
            (prim::NUM, B::Number),
            (prim::BOOL, B::Boolean),
            (prim::BIGINT, B::BigInt),
            (prim::SYMBOL, B::Symbol),
        ]
        .into_iter()
        .filter(|&(bit, _)| p & bit != 0)
        .map(|(_, ns)| ns)
        .collect();
        !self.builtin_chain_written(&ns)
    }

    /// Rule FORIN-KEYS: may the chain of a value whose intrinsic prototype
    /// is one of builtins `ns` hold a key the program wrote: a write
    /// (`native_writes`: a store, an accessor, E5/E6/E7, a reach into
    /// unmodeled code, another unit's write) on `%Object.prototype%` (where
    /// every write through a builtin prototype value is also recorded,
    /// `Model::native_proto_alias`) or on that prototype's own token.
    fn builtin_chain_written(&self, ns: &[crate::model::BuiltinNs]) -> bool {
        self.native_writes
            .keys()
            .any(|&(w, _)| match &self.toks[w as usize] {
                TokKind::ObjectProto => true,
                TokKind::NativeProto(_, Some(n)) => ns.contains(n),
                _ => false,
            })
    }

    /// Rule FORIN-KEYS (b), with EK-ARRAY: the keys a for-in over Array
    /// `t` visits: its own enumerable keys (its element keys, the
    /// Number-key names `number_key_atoms`, and the names the program
    /// wrote on it, `array_enum_names`, rule EK-ENTRY's `unlisted_entries`),
    /// then its chain's: `%Array.prototype%` and `%Object.prototype%` hold
    /// no enumerable built-in member (clause 18), so only a key the program
    /// wrote there, which `builtin_chain_written` rules out. `None` when its
    /// own keys are not known or its chain may hold another object (a
    /// prototype the program gave it).
    fn array_for_in_keys(&mut self, t: Tok) -> Option<Vec<Atom>> {
        if self.forin_arr_sabotage
            || !self.own_props_modelled(t)
            || self.builtin_chain_written(&[crate::model::BuiltinNs::Array])
        {
            return None;
        }
        let born_chain = self.proto_node.get(&t).is_none_or(|&pn| {
            let nd = &self.nodes[pn as usize];
            nd.prim == 0 && nd.pts.to_sorted().iter().all(|&p| self.collapsed_end(t, p))
        });
        if !born_chain {
            return None;
        }
        let mut keys = self.array_enum_names(t)?;
        keys.extend(self.unlisted_entries(t)?);
        keys.extend(self.number_key_atoms());
        keys.sort_unstable();
        keys.dedup();
        Some(keys)
    }

    /// The runs of body `ft` for `keys`, made on first use. `None`: the body
    /// does not take its key as a fresh slot, so it ran with every key
    /// instead; else whether a run was new.
    fn for_in_key_runs(
        &mut self,
        call: CallId,
        ft: Tok,
        keys: &[Atom],
        refl: bool,
    ) -> Option<bool> {
        let mut made = false;
        for &k in keys {
            made |= !self
                .sum
                .inst_key
                .contains_key(&(6, k, ft, crate::summary::RunVal::Any));
            let inst = self.instance((6, k, ft));
            match self.sum.insts[inst as usize].params.first().copied() {
                // The run reads no key.
                Some(NO_NODE) => {}
                // A fresh slot: the run's key (its key variable's copy holds
                // the key's atom, `instance`). The run binds that one String
                // (14.7.5.10 %ForInIteratorPrototype%.next): a String
                // constant, so `'x ' + key` in the run is a constant too.
                Some(p) if self.nodes[p as usize].frame == inst + 1 => {
                    let set = self.str_set(&[k]);
                    let set = self.run_born(set);
                    self.add_s(p, &[], prim::STR, set);
                }
                _ => {
                    self.for_in_every_key(call, ft, refl);
                    return None;
                }
            }
        }
        Some(made)
    }

    /// FORIN1: a body with no per-key runs (not summarized: the activation
    /// pass, a refused summary) runs once, shared, with its key parameter
    /// holding the keys `for_in_keys` lists for each value it iterates
    /// (ECMA-262 14.7.5.9 EnumerateObjectProperties, 14.7.5.10
    /// %ForInIteratorPrototype%.next: a key is yielded only while it names
    /// an own enumerable String-keyed property of the object or of its
    /// chain; the built-in members of `%Object.prototype%` are not
    /// enumerable, 20.1.3). The union over the iterated values holds every
    /// key any iteration binds, so the run covers the loop; a key written
    /// later joins the union (`settle_for_in`); a value whose keys are not
    /// known runs the body with every key (`for_in_every_key`).
    fn for_in_named_run(&mut self, call: CallId, ft: Tok, keys: &[Atom]) -> bool {
        let k = match self.for_in_named_call.get(&(call, ft)) {
            Some(&(_, k)) => k,
            None => {
                let k = self.node_l("forin-names");
                let mut cs = self.calls[call as usize].clone();
                cs.args = vec![k];
                let nc = self.calls.len() as CallId;
                self.calls.push(cs);
                self.for_in_named_call.insert((call, ft), (nc, k));
                self.call_tok(nc, ft, None);
                k
            }
        };
        if keys.is_empty() {
            return false;
        }
        let mut v = keys.to_vec();
        v.sort_unstable();
        v.dedup();
        let set = self.str_set(&v);
        let set = self.run_born(set);
        let before = (self.nodes[k as usize].prim, self.nodes[k as usize].strs);
        self.add_s(k, &[], prim::STR, set);
        before != (self.nodes[k as usize].prim, self.nodes[k as usize].strs)
    }

    /// Run for-in body `ft` once with every key (the loop as it is).
    #[track_caller]
    /// `refl` (P-PROTOKEY): the loop walks a reflective own-key list
    /// (`Object.getOwnPropertyNames`, a descriptors object's keys), whose
    /// keys are reflective (`reflective_key_strs`), not unknown Strings.
    pub(crate) fn for_in_every_key(&mut self, call: CallId, ft: Tok, refl: bool) {
        if for_in_diag() {
            eprintln!(
                "perry: wpfacts forindiag every-key body={} at={}",
                self.funcs[self.tok_fn(ft) as usize].name,
                std::panic::Location::caller()
            );
        }
        // The loop as it is: its key is any String key of the value
        // (14.7.5.10: a String, never a Symbol); per subject, since one
        // loop may walk a reflective list and another value's keys.
        if let Some(&k) = self.calls[call as usize].args.first() {
            if refl {
                let set = self.reflective_key_strs();
                self.add_s(k, &[], prim::STR, set);
            } else {
                self.add_prim(k, prim::STR);
            }
        }
        if self.for_in_any.insert((call, ft)) {
            self.call_tok(call, ft, None);
        }
    }

    /// The keys a for-in run of body `f` over `t` visits, as far as the
    /// solve knows them now: `t` is a subject of ENUM3 (`enum_subject`:
    /// its enumerable keys are the names the program wrote on it), a
    /// literal (its chain is `Object.prototype`, or its class's prototype
    /// whose program-written keys are listed, `proto_writers`) not escaped
    /// and not HARD, never written under a key no name lists
    /// (`enum_any_written`), with no computed member and no `__proto__`,
    /// whose chain gets no enumerable key from the program (nothing writes
    /// `Object.prototype`, `object_proto_written`); a body defining a
    /// property under its key also needs each key to be one generation
    /// named (`for_in_define_keys`). The keys are its birth keys, its
    /// methods and every enumerable field the program wrote
    /// (`Node::enum_key`); keys written later get their run once the
    /// worklist is empty (`settle_for_in`).
    ///
    /// A for-of over `Object.keys(o)` or `Object.getOwnPropertyNames(o)`
    /// (`KeyList`) visits the keys rule EK or PK lists for `t`, the same
    /// constants `Cons::OwnKeys` / `Cons::OwnNames` give its array.
    fn for_in_keys(&mut self, f: FnIdx, t: Tok, list: KeyList) -> Option<Vec<Atom>> {
        let keys = match list {
            KeyList::ForIn if t != TOP && self.array_literal(t) => self.array_for_in_keys(t)?,
            KeyList::ForIn => self.enum_keys(t)?,
            KeyList::OwnKeys if t != TOP && self.own_props_modelled(t) => {
                self.own_enum_keys(t, true)?
            }
            KeyList::OwnKeys => return None,
            KeyList::OwnNames if t != TOP => self.proto_names(t)?,
            KeyList::OwnNames => return None,
        };
        // A map of rule R-DESCS-KEYED defines the accessors of an object it
        // describes: a definition under a key not named before installs them
        // for the lookups made before it too (`accessor_installed`), as for
        // a key a descriptor map gained (rule R-MAP-KEYS).
        if self.for_in_defines.contains(&f)
            && !self.descs_maps.contains_key(&t)
            && keys.iter().any(|a| !self.for_in_define_keys.contains(a))
        {
            return None;
        }
        Some(keys)
    }

    /// The enumerable String keys of literal `t` and of its chain, as far
    /// as the solve knows them now (`for_in_keys` without its body's
    /// defines): `None` when they are not known.
    pub(crate) fn enum_keys(&self, t: Tok) -> Option<Vec<Atom>> {
        self.literal_enum_keys(t, false, true)
    }

    /// The enumerable String keys of literal `t`: its own ones
    /// only (`own_only`, rule EK-OWN, `Object.keys`), else those of its chain too
    /// (for-in). ECMA-262 20.1.2.18 `Object.keys` runs
    /// EnumerableOwnProperties (7.3.23), which reads [[OwnPropertyKeys]]
    /// of `t` alone: a key on `Object.prototype` or on a prototype the
    /// literal's chain holds is no own key, so neither a write onto
    /// `Object.prototype` (`object_proto_written`), nor a chain that may
    /// hold another object, nor a program write onto its class's
    /// prototype (`proto_writers`) changes them. Only a for-in
    /// (14.7.5.9 EnumerateObjectProperties) visits the chain's keys.
    ///
    /// `strict`: `None` also when it was written under a key no name lists
    /// (`enum_any_written`); else only under a key of unknown String
    /// (`unknown_key_written`), the entries of its shaped and numeric
    /// stores then being listed by `own_keys_of` (rule EK-ENTRY).
    fn literal_enum_keys(&self, t: Tok, own_only: bool, strict: bool) -> Option<Vec<Atom>> {
        if self.descs_maps.contains_key(&t) {
            return self.descs_enum_keys(t, own_only, self.written_unlisted(t, strict));
        }
        let TokKind::Obj(tm, _) = self.toks[t as usize] else {
            return None;
        };
        let tpl = &self.tmpls[tm as usize];
        let literal = matches!(
            tpl.kind,
            TmplKind::Lit { .. }
                | TmplKind::Class {
                    literal_shape: true,
                    ..
                }
        );
        // Rule R-FORIN-INST: a class instance's own keys, and for a for-in
        // the enumerable ones of its class chain.
        let inst = matches!(
            tpl.kind,
            TmplKind::Class {
                literal_shape: false,
                ..
            }
        ) && !self.foreign.contains_key(&tm)
            && tpl.native_parent.is_none();
        if !(literal || inst)
            || tpl.has_computed_members
            || !self.enum_subject(t)
            || self.is_escaped(t)
            || self.hard.contains_key(&t)
            || self.written_unlisted(t, strict)
            || (!own_only && self.object_proto_written())
        {
            return None;
        }
        // The keys below are the object's own and its template's methods:
        // the chain beyond them is `%Object.prototype%`, whose members are
        // not enumerable. A chain that may hold another object (the literal
        // `{ __proto__: p }`, B.3.1; a relink) also visits that object's
        // enumerable keys (14.7.5.9 EnumerateObjectProperties, 14.7.5.10):
        // the general walk runs.
        let born_chain = self.proto_node.get(&t).is_none_or(|&pn| {
            let nd = &self.nodes[pn as usize];
            nd.prim == 0
                && nd
                    .pts
                    .to_sorted()
                    .iter()
                    .all(|&p| match self.toks[p as usize] {
                        _ if self.collapsed_end(t, p) => true,
                        TokKind::Proto(pm) => pm == tm,
                        _ => false,
                    })
        });
        if !own_only && !born_chain && !inst {
            return None;
        }
        let star = |a: Atom| self.atoms[a as usize] == crate::STAR_KEY;
        if self
            .accessor_keys
            .get(&t)
            .is_some_and(|ks| ks.iter().any(|&a| star(a)))
        {
            return None;
        }
        let mut keys: Vec<Atom> = Vec::new();
        // A class's accessors and methods are its prototype's.
        let (accessors, members): (&[Atom], &[Atom]) = match inst {
            true => (&[], &[]),
            false => (&tpl.accessor_keys, &tpl.proto_members),
        };
        let own = tpl.birth_keys.iter().chain(accessors);
        // An accessor a definition gave the instance itself.
        let defined = self
            .accessor_keys
            .get(&t)
            .filter(|_| inst)
            .into_iter()
            .flatten();
        let chain = match inst && !own_only {
            true => self.inst_chain_keys(t, tm)?,
            false => Vec::new(),
        };
        // The literal's methods, not its prototype's `constructor` (which
        // is not enumerable).
        let methods = members
            .iter()
            .filter(|&&a| self.atoms[a as usize] != "constructor");
        // The enumerable fields the program wrote (ENUM3).
        let written = self.field_keys.get(&t).into_iter().flatten().filter(|&&a| {
            self.fields
                .get(&(t, a))
                .is_some_and(|&n| self.nodes[n as usize].enum_key())
        });
        let all = own.chain(methods).chain(written);
        for &a in all.chain(defined).chain(&chain) {
            let name = self.atoms[a as usize].as_str();
            // An entry of names on the instance or its chain (rule M3: a
            // numeric name of unknown value) names no one key.
            if name == "__proto__" || star(a) || inst && self.atom_is_mark(a) {
                return None;
            }
            // A key whose text a solver rule made (`spelled_atoms`): the
            // run of such a key may write a key made from it in turn
            // (`o[k + "x"] = v` in the body: "a", "ax", "axx", ...), so per-
            // key runs need not end. The keys a program can spell are
            // finitely many; past them the body runs once with every key.
            if self.spelled_atoms.is_some_and(|n| a as usize >= n) {
                return None;
            }
            // A symbol is no for-in key.
            if !name.starts_with(crate::builtins::WK_PREFIX)
                && self.enum_string_key(a)
                && !keys.contains(&a)
            {
                keys.push(a);
            }
        }
        if !own_only
            && !inst
            && self
                .proto_writers
                .keys()
                .any(|&(w, a)| w == tm && !keys.contains(&a))
        {
            return None;
        }
        Some(keys)
    }

    /// Rule R-FORIN-INST: the enumerable String keys on the class chain of
    /// instance `t` of class `tm` (ECMA-262 14.7.5.9
    /// EnumerateObjectProperties visits those of the prototypes too), as
    /// far as the solve knows them now, a superset. ClassDefinitionEvaluation
    /// (15.7.14) defines `constructor`, methods and accessors with
    /// [[Enumerable]] false, 10.2.5 MakeConstructor a function's
    /// `prototype.constructor`; a [[Set]] of a present property keeps the
    /// attribute (10.1.9.2 step 2.d, 10.1.6.3), so a link's keys are what
    /// the program added: the fields it wrote, the accessors it defined,
    /// and a born member a definition may have made enumerable
    /// (`member_enumerable`). A literal as a link (`F.prototype = {..}`)
    /// gives its own.
    ///
    /// `None`: a link is no such object, or its names are not known: it is
    /// foreign, escaped, has a computed member, was written or defined
    /// under a key no name lists, or lost a property (a member deleted and
    /// stored again is enumerable, 10.1.9.2 step 2.e; `stop_lost`). The
    /// chain ends at `Object.prototype` (`object_proto_written`).
    fn inst_chain_keys(&self, t: Tok, tm: TmplId) -> Option<Vec<Atom>> {
        let ends = |p: Tok, why: &str| {
            if for_in_diag() {
                eprintln!(
                    "perry: wpfacts forindiag   chain of {} ends at {}: {why}",
                    self.tok_name(t),
                    self.tok_name(p)
                );
            }
            None
        };
        let mut out: Vec<Atom> = Vec::new();
        let mut seen: Vec<Tok> = Vec::new();
        let mut todo: Vec<(Tok, TmplId, Option<TmplId>)> = vec![(t, tm, Some(tm))];
        while let Some((q, qm, born)) = todo.pop() {
            let links = match (self.proto_node.get(&q), born) {
                (Some(&pn), _) => {
                    let nd = &self.nodes[pn as usize];
                    if nd.prim != 0 || nd.dropped() {
                        return ends(q, "its prototype is not known");
                    }
                    nd.pts.to_sorted()
                }
                (None, Some(b)) => vec![*self.tok_index.get(&TokKind::Proto(b))?],
                (None, None) if self.tmpls[qm as usize].parent_value.is_some() => {
                    return ends(q, "its parent is not known");
                }
                (None, None) => Vec::new(),
            };
            for p in links {
                if self.collapsed_end(t, p) || self.collapsed_end(q, p) || seen.contains(&p) {
                    continue;
                }
                seen.push(p);
                let pm = match self.toks[p as usize] {
                    TokKind::Proto(pm) => pm,
                    TokKind::Obj(lm, _)
                        if matches!(
                            self.tmpls[lm as usize].kind,
                            TmplKind::Lit { .. }
                                | TmplKind::Class {
                                    literal_shape: true,
                                    ..
                                }
                        ) =>
                    {
                        out.extend(self.enum_keys(p)?);
                        continue;
                    }
                    _ => return ends(p, "no class prototype"),
                };
                let ptpl = &self.tmpls[pm as usize];
                let class = matches!(
                    ptpl.kind,
                    TmplKind::Class {
                        literal_shape: false,
                        ..
                    }
                );
                if !(class || matches!(ptpl.kind, TmplKind::FnInst { .. }))
                    || self.foreign.contains_key(&pm)
                    || ptpl.has_computed_members
                    || ptpl.native_parent.is_some()
                    || self.is_escaped(p)
                    || self.enum_any_written(p)
                    || self.members_lost(p)
                {
                    return ends(p, "its names are not known");
                }
                // An accessor under a new key is enumerable only if its
                // descriptor says so (10.1.6.3 step 2.c).
                let acc = self.accessor_keys.get(&p).into_iter().flatten();
                let acc = acc.filter(|&&a| {
                    !self.member_defs.contains_key(&(p, a)) || self.member_enumerable(p, a)
                });
                let written = self.field_keys.get(&p).into_iter().flatten().filter(|&&a| {
                    self.fields
                        .get(&(p, a))
                        .is_some_and(|&n| self.nodes[n as usize].enum_key())
                        && (class || self.atoms[a as usize] != "constructor")
                });
                let named = self.proto_writers.keys().filter(|&&(w, _)| w == pm);
                let added = acc
                    .chain(written)
                    .chain(named.map(|(_, a)| a))
                    .filter(|a| !ptpl.proto_members.contains(a));
                let shown = ptpl
                    .proto_members
                    .iter()
                    .filter(|&&a| self.member_enumerable(p, a));
                for &a in added.chain(shown) {
                    if !out.contains(&a) {
                        out.push(a);
                    }
                }
                todo.push((p, pm, ptpl.parent));
            }
        }
        Some(out)
    }

    /// May class prototype `t` have lost a member it was born with, or had
    /// one defined under a key no name lists? Not while only definitions
    /// under named keys made it HARD (R-NAMES-DEFINE).
    fn members_lost(&self, t: Tok) -> bool {
        !self.forininst_sabotage && self.proto_names_lost(t)
    }

    /// May a definition have made member `a`, which class prototype `t` was
    /// born with, enumerable? ECMA-262 10.1.6.3
    /// ValidateAndApplyPropertyDescriptor changes [[Enumerable]] of a
    /// present property only to a field the descriptor has, which is
    /// ToBoolean of its `enumerable` (6.2.6.5 step 3): not while each
    /// descriptor lacks it or holds `false`, `undefined` or `null` there.
    fn member_enumerable(&self, t: Tok, a: Atom) -> bool {
        !self.forininst_sabotage
            && self
                .member_defs
                .get(&(t, a))
                .is_some_and(|v| v.iter().any(|&en| self.may_be_enumerable(en)))
    }

    /// May a descriptor whose `enumerable` is what `en` holds (`NO_NODE`:
    /// not known) make its property enumerable (ToBoolean, 6.2.6.5 step 3)?
    pub(crate) fn may_be_enumerable(&self, en: NodeId) -> bool {
        en == NO_NODE || {
            let nd = &self.nodes[en as usize];
            nd.dropped()
                || !nd.pts.is_empty()
                || nd.prim & !(prim::FALSE | prim::UNDEF | prim::NULL) != 0
        }
    }

    /// Is `a` a member class prototype `t` was born with, and still not
    /// enumerable (15.7.14)?
    pub(crate) fn member_hidden(&self, t: Tok, a: Atom) -> bool {
        let TokKind::Proto(tm) = self.toks[t as usize] else {
            return false;
        };
        let tpl = &self.tmpls[tm as usize];
        matches!(
            tpl.kind,
            TmplKind::Class {
                literal_shape: false,
                ..
            }
        ) && tpl.proto_members.contains(&a)
            && !self.is_escaped(t)
            && !self.members_lost(t)
            && !self.member_enumerable(t, a)
    }

    /// The own enumerable String keys of `t` as far as the solve knows
    /// them now: a literal's (`enum_keys`) or an intrinsic's
    /// (`intrinsic_enum_keys`).
    fn own_enum_keys(&self, t: Tok, strict: bool) -> Option<Vec<Atom>> {
        match self.toks[t as usize] {
            TokKind::ObjectProto | TokKind::Builtin(_) | TokKind::BuiltinFn(_) => {
                self.intrinsic_enum_keys(t, strict)
            }
            _ => self.literal_enum_keys(t, true, strict),
        }
    }

    /// Rule EK-INTRINSIC: the own enumerable String keys of an intrinsic
    /// whose realm properties are all non-enumerable (`own_props_modelled`:
    /// ECMA-262 18, every property the specification gives a built-in
    /// object is `[[Enumerable]]: false`, and a [[Set]] of such a key keeps
    /// it so) are the keys the program put on it: the fields it wrote
    /// (`Node::enum_key`), the keys of its accessors and the keys a write
    /// reached it under (`native_writes`), a superset of its enumerable
    /// ones. `Object.prototype` (with every builtin prototype collapsed
    /// into it, `TokKind::ObjectProto`), a global namespace or constructor,
    /// a builtin function. `None` when it is HARD, was written under a key
    /// no name lists (`enum_any_written`, a `native_writes` entry of every
    /// key), or holds a key a solver rule made (`spelled_atoms`, as
    /// `enum_keys`).
    fn intrinsic_enum_keys(&self, t: Tok, strict: bool) -> Option<Vec<Atom>> {
        if self.hard.contains_key(&t) || self.written_unlisted(t, strict) {
            return None;
        }
        let writes: Vec<Atom> = self
            .native_writes
            .range((t, None)..=(t, Some(Atom::MAX)))
            .map(|(&(_, a), _)| a)
            .collect::<Option<Vec<Atom>>>()?;
        let written = self.field_keys.get(&t).into_iter().flatten().filter(|&&a| {
            self.fields
                .get(&(t, a))
                .is_some_and(|&n| self.nodes[n as usize].enum_key())
        });
        let acc = self.accessor_keys.get(&t).into_iter().flatten();
        let mut keys: Vec<Atom> = Vec::new();
        for &a in written.chain(acc).chain(writes.iter()) {
            let name = self.atoms[a as usize].as_str();
            // A symbol or an internal key (the inspect hook) is no String
            // key, whoever made its atom.
            if name.starts_with(crate::builtins::WK_PREFIX) || !self.enum_string_key(a) {
                continue;
            }
            if name == "__proto__"
                || name == crate::STAR_KEY
                || self.spelled_atoms.is_some_and(|n| a as usize >= n)
            {
                return None;
            }
            if !keys.contains(&a) {
                keys.push(a);
            }
        }
        Some(keys)
    }

    /// Rule EK (`Cons::OwnKeys`): dst ⊇ the own enumerable String keys of
    /// `t` (ECMA-262 7.3.23 EnumerableOwnProperties, 10.1.11.1
    /// OrdinaryOwnPropertyKeys). A literal whose keys are known
    /// (`enum_keys`: not escaped, not HARD, no computed member, never
    /// written under a key no name lists) gives those keys, a superset of
    /// its own ones; it is looked at again in `settle_for_in`. Any other
    /// value (⊤ among them) gives any String.
    pub(crate) fn own_keys_of(&mut self, t: Tok, dst: NodeId) -> bool {
        let array = t != TOP && self.array_literal(t);
        let keys = if t == TOP || !self.own_props_modelled(t) {
            None
        } else if array {
            self.array_enum_names(t)
        } else {
            self.own_enum_keys(t, false)
        };
        // Rule EK-ENTRY: the entries its shaped and numeric stores wrote.
        let entries = match keys {
            Some(_) => self.unlisted_entries(t),
            None => Some(Vec::new()),
        };
        let keys = keys.filter(|_| entries.is_some());
        let before = (self.nodes[dst as usize].prim, self.nodes[dst as usize].strs);
        match keys {
            // P-PROTOKEY: the keys of a descriptors object are its source's
            // own keys, enumerable or not: a reflective key.
            None if self.reflective_box(t) => {
                let set = self.reflective_key_strs();
                self.add_s(dst, &[], prim::STR, set);
            }
            None => self.add_prim(dst, prim::STR),
            Some(mut v) => {
                if self.own_keys_seen.insert((t, dst)) {
                    self.own_keys_on.push((t, dst));
                }
                // Rule EK-ARRAY: an Array's element keys, born at run time.
                if array {
                    let mut e = self.number_key_atoms();
                    e.sort_unstable();
                    let set = self.str_set(&e);
                    let set = self.run_born(set);
                    self.add_s(dst, &[], prim::STR, set);
                }
                v.extend(entries.into_iter().flatten());
                if !v.is_empty() {
                    v.sort_unstable();
                    v.dedup();
                    let set = self.str_set(&v);
                    let set = self.run_born(set);
                    self.add_s(dst, &[], prim::STR, set);
                }
            }
        }
        before != (self.nodes[dst as usize].prim, self.nodes[dst as usize].strs)
    }

    /// Was `t` written under a key its key list cannot name: with `strict`
    /// any key no name lists (`enum_any_written`), else a key of unknown
    /// String only (`unknown_key_written`).
    fn written_unlisted(&self, t: Tok, strict: bool) -> bool {
        match strict {
            true => self.enum_any_written(t),
            false => self.unknown_key_written(t),
        }
    }

    /// Was `t` written under a key of unknown String: its any-key field
    /// (`named_any` of an Array) holds a value. A shaped store (a key of
    /// known entries, `key_store_node`) and a Number-key store
    /// (`numeric_field`) write keys their entries spell (EK-ENTRY).
    fn unknown_key_written(&self, t: Tok) -> bool {
        let any = match self.is_elem_array(t) {
            true => self.named_any.get(&t),
            false => self.field_any.get(&t),
        };
        any.is_some_and(|&n| self.node_held(n))
    }

    /// Rule EK-ENTRY: the keys `t` was written under beside the names its
    /// fields list, as String entries: each held shaped store's shape
    /// (`shape_entry_atoms`; ECMA-262 10.1.9 OrdinarySet creates the own
    /// property under exactly the key the store names, so its own keys
    /// gain only names the store's key may spell) and, when its numeric
    /// field holds a value, the Number-key names (`number_key_atoms`).
    /// `None` when a shape has no entry form.
    fn unlisted_entries(&mut self, t: Tok) -> Option<Vec<Atom>> {
        let mut out = Vec::new();
        let shaped: Vec<KeyShapeId> = self
            .shaped_of
            .get(&t)
            .into_iter()
            .flatten()
            .filter(|&&(_, n, store)| store && self.node_held(n))
            .map(|&(s, _, _)| s)
            .collect();
        for s in shaped {
            out.extend(self.shape_entry_atoms(s)?);
        }
        let numeric = self
            .atom_index
            .get(crate::model::NUM_KEY)
            .and_then(|&a| self.fields.get(&(t, a)))
            .is_some_and(|&n| self.node_held(n));
        if numeric {
            out.extend(self.number_key_atoms());
        }
        Some(out)
    }

    /// Is `t` an Array the program made (`TmplKind::Arr`, not a marker)?
    fn array_literal(&self, t: Tok) -> bool {
        matches!(self.toks[t as usize], TokKind::Obj(tm, _)
            if matches!(self.tmpls[tm as usize].kind, TmplKind::Arr { .. }))
            && self.is_elem_array(t)
    }

    /// Rule EK-ARRAY: the own enumerable String keys of an Array are its
    /// element keys and the names the program wrote on it (ECMA-262 10.4.2
    /// Array exotic objects, 10.1.11.1 OrdinaryOwnPropertyKeys; 10.4.2.4
    /// `length` is not enumerable, 7.3.23 EnumerableOwnProperties). An
    /// element is stored under an integer index or, through a Number key
    /// the model keeps among the elements (`field_any`), under ToString of
    /// that Number (7.1.19, 6.1.6.1.20): the Number-key names
    /// (`number_key_atoms`, added by `own_keys_of`), none a member name of
    /// `Array.prototype`. This gives the written names (`Node::enum_key`
    /// fields, accessor keys); `None` (any String) when
    /// it is escaped or HARD, was written under a key of unknown String
    /// (`unknown_key_written`; a shaped store's entries are listed by
    /// `own_keys_of`, rule EK-ENTRY) or holds a key a solver rule made
    /// (`spelled_atoms`, as `enum_keys`) or `__proto__`.
    fn array_enum_names(&self, t: Tok) -> Option<Vec<Atom>> {
        if self.is_escaped(t) || self.hard.contains_key(&t) || self.unknown_key_written(t) {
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
            if name.starts_with(crate::builtins::WK_PREFIX) || !self.enum_string_key(a) {
                continue;
            }
            if name == "__proto__"
                || name == crate::STAR_KEY
                || self.spelled_atoms.is_some_and(|n| a as usize >= n)
            {
                return None;
            }
            if !keys.contains(&a) {
                keys.push(a);
            }
        }
        Some(keys)
    }

    /// Rule PK: the own String keys of `t` when `t` is the prototype of a
    /// class of this unit whose keys are known: the keys its class
    /// definition creates on it (ECMA-262 15.7.14 ClassDefinitionEvaluation:
    /// `constructor`, each non-static method and accessor) plus the names
    /// the program wrote on it, a superset of its own ones. `None` (any
    /// String) when it escaped, is HARD, has a computed member, was written
    /// under a key no name lists, has an accessor of an unknown key, holds
    /// a key a solver rule made (`spelled_atoms`, as `enum_keys`) or
    /// `__proto__`, or is another unit's class (its prototype lists only
    /// its contract's methods).
    pub(crate) fn proto_names(&self, t: Tok) -> Option<Vec<Atom>> {
        self.proto_keys(t, false)
    }

    /// The own keys of `t` as `proto_names` lists them, and the symbols
    /// among them (10.1.11.1 OrdinaryOwnPropertyKeys): never a private name
    /// nor an internal slot, which are no property keys.
    pub(crate) fn proto_own_keys(&self, t: Tok) -> Option<Vec<Atom>> {
        if t == TOP {
            return None;
        }
        self.proto_keys(t, true)
    }

    fn proto_keys(&self, t: Tok, symbols: bool) -> Option<Vec<Atom>> {
        let TokKind::Proto(tm) = self.toks[t as usize] else {
            return None;
        };
        let tpl = &self.tmpls[tm as usize];
        if !matches!(
            tpl.kind,
            TmplKind::Class {
                literal_shape: false,
                ..
            }
        ) || self.foreign.contains_key(&tm)
            || tpl.has_computed_members
            || self.is_escaped(t)
            || self.proto_names_lost(t)
            || self.enum_any_written(t)
        {
            return None;
        }
        let star = |a: Atom| self.atoms[a as usize] == crate::STAR_KEY;
        let acc = match self.namesdefine_sabotage {
            true => None,
            false => self.accessor_keys.get(&t),
        };
        let acc = acc.into_iter().flatten();
        // A field node a lookup made (`o.k` read through the chain, a realm
        // read of `@@toStringTag`) names no property: [[Get]] creates none
        // (ECMA-262 10.1.8.1). A written one holds the stored value.
        let written = self.field_keys.get(&t).into_iter().flatten().filter(|&&a| {
            self.fields
                .get(&(t, a))
                .is_some_and(|&n| self.node_held(n) || self.nodes[n as usize].enum_key())
        });
        let named = self
            .proto_writers
            .keys()
            .filter(|&&(w, _)| w == tm)
            .map(|(_, a)| a);
        let mut keys: Vec<Atom> = Vec::new();
        for &a in tpl
            .proto_members
            .iter()
            .chain(acc)
            .chain(written)
            .chain(named)
        {
            let name = self.atoms[a as usize].as_str();
            if name == "__proto__" || star(a) || self.spelled_atoms.is_some_and(|n| a as usize >= n)
            {
                return None;
            }
            // A symbol is no String key.
            let listed = match symbols {
                true => !self.is_private_atom(a) && !self.is_internal_atom(a),
                false => !name.starts_with(crate::builtins::WK_PREFIX) && self.enum_string_key(a),
            };
            if listed && !keys.contains(&a) {
                keys.push(a);
            }
        }
        Some(keys)
    }

    /// R-NAMES-DEFINE: may the HARD class prototype `t` have an own name
    /// `proto_keys` does not list? Not while only definitions under NAMED
    /// keys marked it (`hard_unseeded`, and no other kind: `stop_lost`): each
    /// creates or changes that one property (ECMA-262 20.1.2.4 -> 7.3.8 ->
    /// 10.1.6.3) and removes none, and its key is a member of the class or
    /// an accessor key of the prototype (`Cons::DefineKey`), both listed
    /// whatever value the descriptor has.
    fn proto_names_lost(&self, t: Tok) -> bool {
        self.hard.contains_key(&t)
            && (!self.hard_unseeded.contains(&t) || self.stop_lost.contains(&t))
    }

    /// Rule PK (`Cons::OwnNames`): dst ⊇ the own String keys of `t`
    /// (ECMA-262 20.1.2.10, 10.1.11.1). A class prototype whose names are
    /// known (`proto_names`) gives those names; it is looked at again in
    /// `settle_for_in`. Any other value (⊤ among them) gives any String.
    pub(crate) fn own_names_of(&mut self, t: Tok, dst: NodeId) -> bool {
        let keys = if t == TOP { None } else { self.proto_names(t) };
        let before = (self.nodes[dst as usize].prim, self.nodes[dst as usize].strs);
        match keys {
            // P-PROTOKEY: any String, a reflective key (`reflective_key_strs`).
            None => {
                let set = self.reflective_key_strs();
                self.add_s(dst, &[], prim::STR, set);
            }
            Some(mut v) => {
                if self.own_names_seen.insert((t, dst)) {
                    self.own_names_on.push((t, dst));
                }
                if !v.is_empty() {
                    v.sort_unstable();
                    v.dedup();
                    let set = self.str_set(&v);
                    let set = self.run_born(set);
                    self.add_s(dst, &[], prim::STR, set);
                }
            }
        }
        before != (self.nodes[dst as usize].prim, self.nodes[dst as usize].strs)
    }

    /// May `Object.prototype`, the chain of every literal, hold a key the
    /// program wrote (`native_writes` on it: a store, an accessor, E5/E6/E7,
    /// a reach into unmodeled code, another unit's write)? A for-in over a
    /// literal visits such a key when it is enumerable. A write into ⊤ is
    /// no such write: ⊤ holds no builtin prototype (`escape`: a runtime
    /// object reaches unknown code as itself, and what may write it is
    /// noted on it), and a literal whose keys are exactly its own is not
    /// escaped, so not in ⊤ either. The write into ⊤ stays a fact about
    /// ⊤'s members, which lookups through ⊤ already read as anything.
    pub(crate) fn object_proto_written(&self) -> bool {
        self.native_writes
            .keys()
            .any(|&(w, _)| matches!(self.toks[w as usize], TokKind::ObjectProto))
    }

    /// Once the worklist is empty: each literal a for-in body ran per key
    /// over is looked at again. A key written on it since gets its run; one
    /// that escaped, turned HARD or was written under a key no name lists
    /// since runs the body once more with every key. True when either
    /// happened.
    pub(crate) fn settle_for_in(&mut self) -> bool {
        let mut more = false;
        for (call, ft, t, list) in self.for_in_runs.clone() {
            if self.for_in_any.contains(&(call, ft)) {
                continue;
            }
            let f = self.tok_fn(ft);
            match self.for_in_keys(f, t, list) {
                None => {
                    if for_in_diag() {
                        self.for_in_diag_why(f, ft, t);
                    }
                    let refl = list == KeyList::OwnNames || self.reflective_box(t);
                    self.for_in_every_key(call, ft, refl);
                    more = true;
                }
                Some(keys) => {
                    more |= self.for_in_runs_of(call, ft, &keys, list == KeyList::OwnNames)
                        != Some(false)
                }
            }
        }
        // FORIN1: the shared named runs, the same way.
        for (call, ft, t, list) in self.for_in_named.clone() {
            if self.for_in_any.contains(&(call, ft)) {
                continue;
            }
            let f = self.tok_fn(ft);
            match self.for_in_keys(f, t, list) {
                None => {
                    if for_in_diag() {
                        self.for_in_diag_why(f, ft, t);
                    }
                    let refl = list == KeyList::OwnNames || self.reflective_box(t);
                    self.for_in_every_key(call, ft, refl);
                    more = true;
                }
                Some(keys) => more |= self.for_in_named_run(call, ft, &keys),
            }
        }
        // Rule FORIN-KEYS (a): the primitives a for-in walked, the same way.
        for (call, ft, p) in self.for_in_prims.clone() {
            if !self.for_in_any.contains(&(call, ft)) && !self.prim_keys_known(p, KeyList::ForIn) {
                self.for_in_every_key(call, ft, false);
                more = true;
            }
        }
        // Rule EK: the keys `Cons::OwnKeys` gave, the same way.
        for (t, dst) in self.own_keys_on.clone() {
            more |= self.own_keys_of(t, dst);
        }
        // Rule PK: the names `Cons::OwnNames` gave, the same way.
        for (t, dst) in self.own_names_on.clone() {
            more |= self.own_names_of(t, dst);
        }
        more
    }
}

/// `PERRY_WPF_FORINDIAG`: print why a for-in body runs with every key.
fn for_in_diag() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| std::env::var_os("PERRY_WPF_FORINDIAG").is_some())
}

impl Model {
    fn for_in_diag_why(&self, f: FnIdx, ft: Tok, t: Tok) {
        let lit = match self.toks[t as usize] {
            TokKind::Obj(tm, _) => {
                let tpl = &self.tmpls[tm as usize];
                format!(
                    "lit={} computed={}",
                    matches!(
                        tpl.kind,
                        TmplKind::Lit { .. }
                            | TmplKind::Class {
                                literal_shape: true,
                                ..
                            }
                    ),
                    tpl.has_computed_members
                )
            }
            _ => "lit=notobj".to_string(),
        };
        eprintln!(
            "perry: wpfacts forindiag body={} tok={} summarized={} inst={} {lit} subj={} escaped={} hard={} anywritten={} protowritten={}",
            self.funcs[f as usize].name,
            self.tok_name(t),
            self.summarized(f),
            self.instantiable(ft),
            self.enum_subject(t),
            self.is_escaped(t),
            self.hard.contains_key(&t),
            self.enum_any_written(t),
            self.object_proto_written()
        );
        let held = |n: NodeId| {
            let nd = &self.nodes[n as usize];
            format!("n{n}(pts={},prim={:#x})", nd.pts.len(), nd.prim)
        };
        let any = self.field_any.get(&t).map(|&n| held(n));
        let shaped: Vec<String> = self
            .shaped_of
            .get(&t)
            .into_iter()
            .flatten()
            .filter(|&&(_, _, store)| store)
            .map(|&(k, n, _)| format!("shape{k}:{}", held(n)))
            .collect();
        eprintln!("perry: wpfacts forindiag   any={any:?} shaped={shaped:?}");
        if let TokKind::Proto(tm) = self.toks[t as usize] {
            let names = |v: &mut dyn Iterator<Item = Atom>| -> Vec<String> {
                v.map(|a| {
                    let late = self.spelled_atoms.is_some_and(|n| a as usize >= n);
                    format!(
                        "{}{}",
                        self.atoms[a as usize],
                        if late { "(late)" } else { "" }
                    )
                })
                .collect()
            };
            eprintln!(
                "perry: wpfacts forindiag   proto names={:?} computed={} foreign={} acc={:?} written={:?} writers={:?}",
                self.proto_names(t).map(|v| v.len()),
                self.tmpls[tm as usize].has_computed_members,
                self.foreign.contains_key(&tm),
                names(&mut self.accessor_keys.get(&t).into_iter().flatten().copied()),
                names(&mut self.field_keys.get(&t).into_iter().flatten().copied()),
                names(
                    &mut self
                        .proto_writers
                        .keys()
                        .filter(|&&(w, _)| w == tm)
                        .map(|&(_, a)| a)
                ),
            );
        }
    }
}
