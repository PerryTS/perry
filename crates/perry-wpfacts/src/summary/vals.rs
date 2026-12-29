//! Value-keyed runs: the one function value a call passes to a called
//! parameter, and the settling of calls that wait for it.
use super::*;

impl Model {
    /// The one function value `call` passes to `f`'s called parameter
    /// (`Summary::called`): the argument holds exactly one token, a
    /// function, and no primitive; else `RunVal::Any` (no argument, a spread,
    /// several or unknown values).
    pub(crate) fn called_val(&mut self, call: CallId, f: FnIdx) -> RunVal {
        if call == NO_NODE {
            return RunVal::Any;
        }
        let Some(s) = self.sum.of.get(&f) else {
            return RunVal::Any;
        };
        let Some(j) = s.called.or(s.switch.as_ref().map(|w| w.0)).or(s.numkey) else {
            return RunVal::Any;
        };
        let c = &self.calls[call as usize];
        let Some(&a) = c.args.get(j as usize).filter(|_| c.spread.is_empty()) else {
            return RunVal::Any;
        };
        let n = &self.nodes[a as usize];
        // Rule REQLIT: a run keyed by its parameter (no switch labels: M3
        // or `Summary::numkey`) of one Number literal of an array index
        // (`Gen::num_literal`), or of a REQLIT run's parameter passed on
        // unchanged (rule KEY-ARG), and nothing else.
        if s.called.is_none() && s.switch.as_ref().is_none_or(|w| w.1.is_empty()) {
            let lit = match n.prim == crate::model::prim::NUM && n.pts.is_empty() {
                true => self.num_literal_index(a).or_else(|| {
                    self.key_nodes
                        .get(&a)
                        .and_then(|&k| self.atoms[k as usize].parse::<u32>().ok())
                }),
                false => None,
            };
            let only_num = s.switch.is_none();
            if let Some(i) = lit {
                return RunVal::Atom(self.num_run_val(i));
            }
            if only_num {
                return RunVal::Any;
            }
        }
        // Rule M1: exactly one string constant, nothing else.
        if s.called.is_none() {
            if n.prim != crate::model::prim::STR
                || !n.pts.is_empty()
                || n.strs < crate::model::STRS_SET0
            {
                return RunVal::Any;
            }
            return match self.str_atoms(n.strs) {
                // A switch compares constants; a keyed run (no labels)
                // reads and writes by a constant or a known prefix.
                // A span holds two members or more (`strs_span`).
                &[x] if self.atom_infix(x).is_none()
                    && self.atom_span(x).is_none()
                    && self.atom_suffix(x).is_none()
                    && (self.atom_excl(x).is_none() || self.atom_pfx_excl(x).is_some())
                    && (self.atom_prefix(x).is_none()
                        || s.switch.as_ref().is_some_and(|w| w.1.is_empty())) =>
                {
                    RunVal::Atom(x)
                }
                _ => RunVal::Any,
            };
        }
        if n.prim != 0 || n.pts.len() != 1 {
            return RunVal::Any;
        }
        let t = n.pts.to_sorted()[0];
        match self.toks[t as usize] {
            TokKind::Func(..) => RunVal::Func(t),
            _ => RunVal::Any,
        }
    }

    /// Rule M1: the string constants `call` passes to `f`'s switched
    /// parameter (a switch with case labels) when the argument holds two or
    /// more of them, or one and other primitives, and no object and no
    /// string of unknown or prefix-only value; else none. A switch compares
    /// with ===: each constant selects its own clauses, every other
    /// primitive none of them (`RunVal::Prim`: one run for those).
    pub(crate) fn switch_vals(&mut self, call: CallId, f: FnIdx) -> Vec<RunVal> {
        if call == NO_NODE {
            return Vec::new();
        }
        let Some(s) = self.sum.of.get(&f) else {
            return Vec::new();
        };
        let Some(j) = s
            .switch
            .as_ref()
            .filter(|w| s.called.is_none() && !w.1.is_empty())
            .map(|w| w.0)
        else {
            return Vec::new();
        };
        let c = &self.calls[call as usize];
        let Some(&a) = c.args.get(j as usize).filter(|_| c.spread.is_empty()) else {
            return Vec::new();
        };
        let n = &self.nodes[a as usize];
        let str = crate::model::prim::STR;
        if !n.pts.is_empty() || (n.prim & str != 0 && n.strs < crate::model::STRS_SET0) {
            return Vec::new();
        }
        let (np, ns) = (n.prim, n.strs);
        // R-SUBSTR-SPAN: a run per member (listed).
        let xs: Vec<u32> = match np & str {
            0 => Vec::new(),
            _ => self.flat_atoms(ns),
        };
        let n = &self.nodes[a as usize];
        if xs.iter().any(|&x| self.atom_is_mark(x)) {
            return Vec::new();
        }
        let mut v: Vec<RunVal> = xs.into_iter().map(RunVal::Atom).collect();
        // The other primitive kinds the argument holds share one run.
        if n.prim & !str != 0 {
            v.push(RunVal::Prim(n.prim & !str));
        }
        if v.len() < 2 {
            return Vec::new();
        }
        v
    }

    /// `f` has a called parameter and the argument `call` passes there
    /// holds no value yet.
    pub(super) fn called_pending(&self, call: CallId, f: FnIdx) -> bool {
        if call == NO_NODE {
            return false;
        }
        let Some(j) = self
            .sum
            .of
            .get(&f)
            .and_then(|s| s.called.or(s.switch.as_ref().map(|w| w.0)))
        else {
            return false;
        };
        let c = &self.calls[call as usize];
        c.spread.is_empty()
            && c.args.get(j as usize).is_some_and(|&a| {
                let n = &self.nodes[a as usize];
                n.prim == 0 && n.pts.is_empty()
            })
    }

    /// Once the worklist is empty: a call that waited for its argument
    /// runs the run of its one function value, or the shared run; a call
    /// that ran the run of one function
    /// value whose argument holds another value since also runs the
    /// shared run (only adds). True when one did.
    pub(crate) fn settle_val_runs(&mut self) -> bool {
        let runs = std::mem::take(&mut self.val_runs);
        let mut more = false;
        let mut keep = Vec::with_capacity(runs.len());
        let mut done: FxHashSet<(CallId, Tok, Option<Tok>, u16)> = FxHashSet::default();
        let mut bound: FxHashMap<(CallId, Tok, Option<Tok>, u16), Vec<RunVal>> =
            FxHashMap::default();
        for r in &runs {
            bound.entry((r.0, r.1, r.2, r.3)).or_default().push(r.4);
        }
        let mut rebound: FxHashSet<(CallId, Tok, Option<Tok>, u16)> = FxHashSet::default();
        for r in runs {
            let (call, ft, x, prim, val) = r;
            let k = (call, ft, x, prim);
            if rebound.contains(&k) {
                continue;
            }
            let now = self.called_val(call, self.tok_fn(ft));
            let vals = match val != RunVal::Any && now != val {
                true => self.switch_vals(call, self.tok_fn(ft)),
                false => Vec::new(),
            };
            if vals.contains(&val)
                || (matches!(val, RunVal::Prim(_))
                    && vals.iter().any(|v| matches!(v, RunVal::Prim(_))))
            {
                if vals.iter().all(|v| bound[&k].contains(v)) {
                    keep.push(r);
                } else {
                    // Rule M1: a constant the argument holds since runs too
                    // (the bind records every constant again).
                    keep.retain(|q: &(CallId, Tok, Option<Tok>, u16, RunVal)| {
                        (q.0, q.1, q.2, q.3) != k
                    });
                    rebound.insert(k);
                    self.bind_layout_run(call, ft, x, prim, true);
                    more = true;
                }
            } else if val == RunVal::Any && self.called_pending(call, self.tok_fn(ft)) {
                // A waiting call whose argument still holds nothing waits on:
                // no value reaches that argument, so the call never runs
                // with one (a loop arm whose source a guard holds back,
                // `settle_record_entry`). A later settle that fills it
                // binds it on the next round.
                keep.push(r);
            } else if val == RunVal::Any {
                // A waiting call: bound now, by what its argument holds
                // (pushes its run's record when it takes one): the run of
                // its one function value, or (Rule M1) the run of each
                // string constant when it holds two or more and nothing
                // else (`switch_vals`); else the shared run.
                let by_val =
                    now != RunVal::Any || !self.switch_vals(call, self.tok_fn(ft)).is_empty();
                self.bind_layout_run(call, ft, x, prim, by_val);
                more = true;
            } else if now == val {
                keep.push(r);
            } else if done.insert((call, ft, x, prim)) {
                self.bind_layout_run(call, ft, x, prim, false);
                more = true;
            }
        }
        self.val_runs.extend(keep);
        more
    }
}
