//! Rule R-KEY-RUN: a method that looks a value up under a key parameter, or
//! stores one under it, runs once per key object.
//!
//! `getData(k) { let d = this.map.get(k); .. this.map.set(k, d); return d }`
//! returns what the Map holds under `k`. A closed Map keeps that apart per
//! key object (R-MAP-GET-KEY, `solve/map_vals.rs`), but one run of the
//! method for every key joins it again. A call binds the parameter to the
//! one value of its argument (ECMA-262 10.2.11), and the parameter is never
//! written (`keyed_param`), so the calls are partitioned by that value:
//! the String constant, the other primitives, the key objects by their
//! layout (`Model::recv_lay`), and all other objects together
//! (`Layout(LAY_NONE)`: an object no key node of its own stands for, ⊤
//! included). Each run's parameter holds exactly its part. Every such split
//! is sound; which methods take it is a matter of precision and price
//! (`key_params`).
//!
//! The split ends by structure. Its String constants are texts older than
//! the solve: a text the solve made (`k + "_"`) keys no run. Its layouts are
//! made by no run of the same split: an object born under a run of `f` for
//! one layout, however far below (the object a constructor makes for an
//! object that run makes), keys no run of `f` (`born_under`). So a chain of
//! runs names each function at most once, and a recursion that makes a new
//! object or a new text per level folds onto one run. Only a run keyed by an
//! object receiver is split: what it births belongs to that receiver.
//!
//! The parts are delivered by one rule per argument node
//! and function (`Cons::KeySplit`): it looks at each object once, whatever number of
//! runs read the argument. An object that arrives late reaches the
//! parameters its layout has, and a parameter added late gets the objects
//! already seen.
use super::map::cons_fields;
use super::*;
use std::collections::BTreeSet;

/// Negative controls of the rules R-MAP-GET-KEY (objects) and R-KEY-RUN
/// (`PERRY_FACTS_SABOTAGE`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum KeySabotage {
    #[default]
    Off,
    /// `mapobjkey`: a key object's node misses the Map's common node.
    Common,
    /// `mapkeyident`: a key no single token names (⊤, a builtin) gets a node
    /// of its own.
    Identity,
    /// `keylateobj`: an object that arrives after a run was bound is lost.
    LateObject,
    /// `keylaterun`: a run bound later misses the objects already seen.
    LateRun,
    /// `keynoident`: the objects without a layout of their own reach no run.
    Rest,
    /// `keywhole`: every run gets the argument's objects whole.
    Whole,
    /// `keyendless`: a run may be keyed by what a run of the same split made.
    Endless,
    /// `keysettle`: a call whose argument gained a key keeps its runs.
    Settled,
}

impl KeySabotage {
    pub fn named(name: Option<&str>) -> Self {
        match name {
            Some("mapobjkey") => Self::Common,
            Some("mapkeyident") => Self::Identity,
            Some("keylateobj") => Self::LateObject,
            Some("keylaterun") => Self::LateRun,
            Some("keynoident") => Self::Rest,
            Some("keywhole") => Self::Whole,
            Some("keyendless") => Self::Endless,
            Some("keysettle") => Self::Settled,
            _ => Self::Off,
        }
    }
}

/// The objects one argument node passes to a function's key parameter, by layout
/// (`Cons::KeySplit`).
#[derive(Clone, Debug)]
pub struct KeySplit {
    /// The function whose runs read the argument.
    f: FnIdx,
    /// Layout -> the objects of it the argument holds so far.
    seen: FxHashMap<u32, Vec<Tok>>,
    /// Layout -> the key parameters of the runs keyed by it.
    params: FxHashMap<u32, Vec<NodeId>>,
    bound: FxHashSet<(u32, NodeId)>,
}

impl KeySplit {
    pub(crate) fn params(&self) -> impl Iterator<Item = NodeId> + '_ {
        self.params.values().flatten().copied()
    }
}

/// `lay` is the layout of an object with a maker key: the run it keys births
/// as that object does.
fn object_lay(lay: u32) -> bool {
    lay != LAY_NONE && matches!(lay & !LAY_MASK, LAY_TOK | LAY_BIRTH)
}

impl Model {
    /// The key parameter whose objects split the runs of `f`: the one its
    /// runs are keyed by (rules M3 and KEY-ARG: no switch labels), when `f`
    /// looks up or stores under it (`key_params`).
    pub(super) fn key_param(&self, f: FnIdx) -> Option<u32> {
        if self.sum.key_params.is_empty() {
            return None;
        }
        let s = self.sum.of.get(&f)?;
        let (j, labels) = s.switch.as_ref()?;
        (labels.is_empty()
            && s.called.is_none()
            && !s.ret_key
            && self.sum.key_params.contains(&(f, *j)))
        .then_some(*j)
    }

    /// May a run of `key` take a key object (see the module comment)?
    pub(super) fn takes_key_object(&self, key: (u8, u32, Tok)) -> bool {
        key.0 == 1
            && object_lay(key.1)
            && matches!(
                self.toks.get((key.1 & LAY_MASK) as usize),
                Some(TokKind::Obj(..))
            )
    }

    /// The part of a key argument `t` belongs to.
    fn key_part(&mut self, f: FnIdx, t: Tok) -> u32 {
        if !matches!(self.toks[t as usize], TokKind::Obj(..)) || !self.key_identity(t) {
            return LAY_NONE;
        }
        let lay = self.recv_lay(t);
        match object_lay(lay) && !self.born_under(f, lay) {
            true => lay,
            false => LAY_NONE,
        }
    }

    /// Was the object layout `lay` names born under a run of `f` for a key
    /// object? Walks what its name is made of: its maker, the call sites and
    /// runs behind it, and the values those runs are keyed by. Each is older
    /// than what it names, so the walk ends, and its answer never changes.
    fn born_under(&mut self, f: FnIdx, lay: u32) -> bool {
        if self.key_sabotage == KeySabotage::Endless {
            return false;
        }
        if !self.sum.lay_makers.contains_key(&lay) {
            let mut fns: Vec<FnIdx> = Vec::new();
            let mut lays = vec![lay];
            let mut chains: Vec<u32> = Vec::new();
            let mut sites: Vec<CallId> = Vec::new();
            let mut seen: FxHashSet<(u8, u32)> = FxHashSet::default();
            loop {
                if let Some(l) = lays.pop() {
                    if l == LAY_NONE || !seen.insert((0, l)) {
                        continue;
                    }
                    if l & !LAY_MASK == LAY_SITE {
                        sites.push(l & LAY_MASK);
                        continue;
                    }
                    if !matches!(l & !LAY_MASK, LAY_TOK | LAY_BIRTH) {
                        continue;
                    }
                    let c = match self.toks.get((l & LAY_MASK) as usize) {
                        Some(&TokKind::Obj(_, c)) => self.run_ctx(c),
                        _ => continue,
                    };
                    let Some((site, maker)) = self.made_entry(c) else {
                        sites.push(c);
                        continue;
                    };
                    sites.push(site);
                    chains.push(self.sum.made_vc[(BORN - 1 - c) as usize]);
                    match maker {
                        Maker::Obj(m, _) => lays.push(LAY_TOK | m),
                        Maker::Site(s) => sites.push(s),
                        Maker::Val => {}
                        Maker::Run(t) => {
                            if let TokKind::Func(_, c) = self.toks[t as usize]
                                && c != NO_CTX
                            {
                                lays.push(self.sum.ctx_lay[c as usize]);
                                chains.push(self.sum.ctx_vc[c as usize]);
                            }
                        }
                    }
                } else if let Some(vc) = chains.pop() {
                    if vc == NO_VC || !seen.insert((1, vc)) {
                        continue;
                    }
                    let (up, g, val) = self.sum.vctx[vc as usize];
                    chains.push(up);
                    if let RunVal::Layout(l) = val
                        && l != LAY_NONE
                    {
                        lays.push(l);
                        if !fns.contains(&g) {
                            fns.push(g);
                        }
                    }
                } else if let Some(s) = sites.pop() {
                    if !seen.insert((2, s)) {
                        continue;
                    }
                    if let Some(&run) = self.sum.call_inst.get(&s) {
                        let it = &self.sum.insts[run as usize];
                        lays.push(it.lay);
                        chains.push(it.vc);
                    }
                } else {
                    break;
                }
            }
            self.charge_work(seen.len() as u64);
            self.sum.lay_makers.insert(lay, fns);
        }
        self.sum.lay_makers[&lay].contains(&f)
    }

    /// The parts of argument `j` of `call`: together every value it holds.
    /// None: it holds nothing yet, there is no such argument, or it holds a
    /// String that is no single constant of the program (the shared run).
    pub(super) fn key_vals(&mut self, call: CallId, f: FnIdx, j: u32) -> Vec<RunVal> {
        let c = &self.calls[call as usize];
        let Some(&a) = c.args.get(j as usize).filter(|_| c.spread.is_empty()) else {
            return Vec::new();
        };
        let n = &self.nodes[a as usize];
        let str = crate::model::prim::STR;
        let mut v: Vec<RunVal> = Vec::new();
        if n.prim & str != 0 {
            match self.key_const(n.strs, true) {
                Some(x)
                    if (x as usize) < self.sum.n_prog_atoms
                        || self.key_sabotage == KeySabotage::Endless =>
                {
                    v.push(RunVal::Atom(x))
                }
                _ => return Vec::new(),
            }
        }
        let kinds = n.prim;
        let toks = n.pts.to_sorted();
        self.charge_work(toks.len() as u64);
        let mut had: FxHashSet<u32> = FxHashSet::default();
        for t in toks {
            let lay = self.key_part(f, t);
            if had.insert(lay) {
                v.push(RunVal::Layout(lay));
            }
        }
        if kinds & !str != 0 {
            v.push(RunVal::Prim(kinds & !str));
        }
        v
    }

    /// `param`, the key parameter of a run keyed by `lay`, holds the
    /// objects of that layout argument `arg` holds, now and later.
    pub(super) fn split_key(&mut self, arg: NodeId, f: FnIdx, param: NodeId, lay: u32) {
        match self.key_sabotage {
            KeySabotage::Whole => return self.edge(arg, param),
            KeySabotage::LateObject => {
                for t in self.nodes[arg as usize].pts.to_sorted() {
                    if self.key_part(f, t) == lay {
                        self.add_tok(param, t);
                    }
                }
                return;
            }
            _ => {}
        }
        let fresh = self.sum.key_splits.len() as u32;
        let split = *self.sum.key_split_of.entry((arg, f)).or_insert(fresh);
        if split == fresh {
            self.sum.key_splits.push(KeySplit {
                f,
                seen: Default::default(),
                params: Default::default(),
                bound: Default::default(),
            });
        }
        let sp = &mut self.sum.key_splits[split as usize];
        if !sp.bound.insert((lay, param)) {
            return;
        }
        sp.params.entry(lay).or_default().push(param);
        if split == fresh {
            self.cons(arg, Cons::KeySplit { split });
            return;
        }
        if self.key_sabotage == KeySabotage::LateRun {
            return;
        }
        let seen = self.sum.key_splits[split as usize]
            .seen
            .get(&lay)
            .cloned()
            .unwrap_or_default();
        self.charge_work(seen.len() as u64 + 1);
        for t in seen {
            self.add_tok(param, t);
        }
    }

    /// `Cons::KeySplit`: the argument gained the objects `toks`.
    pub(crate) fn key_split_apply(&mut self, split: u32, toks: &[Tok]) {
        let f = self.sum.key_splits[split as usize].f;
        for &t in toks {
            let lay = self.key_part(f, t);
            if lay == LAY_NONE && self.key_sabotage == KeySabotage::Rest {
                continue;
            }
            let sp = &mut self.sum.key_splits[split as usize];
            sp.seen.entry(lay).or_default().push(t);
            let params = sp.params.get(&lay).cloned().unwrap_or_default();
            self.charge_work(params.len() as u64);
            for p in params {
                self.add_tok(p, t);
            }
        }
    }
}

/// What a member of one name does with its arguments.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum KeyUse {
    /// Its result is, or is read from, what a Map holds under argument `.0`.
    Lookup(u32),
    /// It stores argument `.0` under argument `.1`.
    Store(u32, u32),
}

/// The (function, parameter) pairs that look up or store under the
/// parameter: from `get` and `set` of a Map (24.1.3.6, 24.1.3.9), through
/// every program function a field holds before the solve and the calls of a
/// member of that field's name. A choice, not a claim: a call that never
/// reaches a Map only makes runs that change nothing.
pub(super) fn key_params(m: &Model) -> FxHashSet<(FnIdx, u32)> {
    let mut out: FxHashSet<(FnIdx, u32)> = FxHashSet::default();
    let mut guards: FxHashMap<NodeId, Vec<NodeId>> = FxHashMap::default();
    let mut calls: FxHashMap<Atom, Vec<CallId>> = FxHashMap::default();
    for node in m.nodes.iter() {
        for c in node.cons.iter() {
            match *c {
                Cons::Guard { from, dst, .. } => guards.entry(from).or_default().push(dst),
                Cons::MCall {
                    key: Key::Named(a),
                    call,
                } => calls.entry(a).or_default().push(call),
                _ => {}
            }
        }
    }
    let mut work: Vec<(Atom, KeyUse)> = Vec::new();
    for &a in calls.keys() {
        match m.atoms[a as usize].as_str() {
            "get" => work.push((a, KeyUse::Lookup(0))),
            "set" => work.push((a, KeyUse::Store(1, 0))),
            _ => {}
        }
    }
    if work.is_empty() {
        return out;
    }
    let fn_of = |x: NodeId| match x {
        NO_NODE => NO_FN,
        x => m.node_fn[x as usize],
    };
    // Node -> the parameters of its own function it is a copy of.
    let mut copies: FxHashMap<NodeId, Vec<u32>> = FxHashMap::default();
    for (f, fi) in m.funcs.iter().enumerate() {
        for (j, &p) in fi.params.iter().enumerate() {
            let mut nodes = vec![p];
            while let Some(x) = nodes.pop() {
                if fn_of(x) != f as FnIdx {
                    continue;
                }
                let of = copies.entry(x).or_default();
                if of.contains(&(j as u32)) {
                    continue;
                }
                of.push(j as u32);
                nodes.extend(m.nodes[x as usize].succ.iter().copied());
                nodes.extend(guards.get(&x).into_iter().flatten().copied());
            }
        }
    }
    let mut names: FxHashMap<FnIdx, BTreeSet<Atom>> = FxHashMap::default();
    for (&(_, a), &n) in m.fields.iter() {
        for t in m.nodes[n as usize].pts.to_sorted() {
            if let TokKind::Func(g, _) = m.toks[t as usize] {
                names.entry(g).or_default().insert(a);
            }
        }
    }
    let results: FxHashMap<NodeId, FnIdx> = m
        .funcs
        .iter()
        .enumerate()
        .map(|(f, fi)| (fi.ret, f as FnIdx))
        .collect();
    let mut known: FxHashSet<(Atom, KeyUse)> = work.iter().copied().collect();
    // (node, parameter): the node holds something looked up under it.
    let mut found: FxHashSet<(NodeId, u32)> = FxHashSet::default();
    while let Some((name, of)) = work.pop() {
        for &call in calls.get(&name).into_iter().flatten() {
            let cs = &m.calls[call as usize];
            let arg = |i: u32| {
                cs.args
                    .get(i as usize)
                    .filter(|_| cs.spread.is_empty())
                    .and_then(|a| Some((fn_of(*a), copies.get(a)?)))
            };
            let mut uses: Vec<(FnIdx, KeyUse)> = Vec::new();
            match of {
                KeyUse::Lookup(q) => {
                    let Some((f, keys)) = arg(q) else { continue };
                    for &j in keys {
                        let mut nodes = vec![cs.ret];
                        while let Some(x) = nodes.pop() {
                            if fn_of(x) != f || !found.insert((x, j)) {
                                continue;
                            }
                            if results.get(&x) == Some(&f) {
                                uses.push((f, KeyUse::Lookup(j)));
                            }
                            let node = &m.nodes[x as usize];
                            nodes.extend(node.succ.iter().copied());
                            // Read behind an `if` (the arm's gate).
                            nodes.extend(guards.get(&x).into_iter().flatten().copied());
                            for c in node.cons.iter() {
                                let (ns, ks) = cons_fields(c);
                                if ks.is_empty() {
                                    nodes.extend(ns);
                                }
                            }
                        }
                    }
                }
                KeyUse::Store(p, q) => {
                    let (Some((f, keys)), Some((_, vals))) = (arg(q), arg(p)) else {
                        continue;
                    };
                    for &j in keys {
                        for &i in vals.iter().filter(|&&i| i != j) {
                            uses.push((f, KeyUse::Store(i, j)));
                        }
                    }
                }
            }
            for (f, of) in uses {
                let (KeyUse::Lookup(j) | KeyUse::Store(_, j)) = of;
                out.insert((f, j));
                for &a in names.get(&f).into_iter().flatten() {
                    if known.insert((a, of)) {
                        work.push((a, of));
                    }
                }
            }
        }
    }
    out
}
