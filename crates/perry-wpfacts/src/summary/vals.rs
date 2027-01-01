//! Value-keyed runs: the one function value a call passes to a called
//! parameter, and the settling of calls that wait for it.
use super::*;

/// Negative controls of rule R-KEY-RESULT (`PERRY_FACTS_SABOTAGE`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RetKeySabotage {
    #[default]
    None,
    /// `keyresult`: the rule is off.
    Off,
    /// `keyresult-nodefault`: a parameter with a default is not followed.
    NoDefault,
    /// `keyresult-first`, a wrong fact: an argument of several constants
    /// runs the run of one of them only.
    First,
    /// `keyresult-late`, a wrong fact: a value that arrives after the call
    /// is bound runs no run.
    Late,
    /// `keyresult-undef`, a wrong fact: `undefined` counts as the empty text.
    Undef,
}

impl RetKeySabotage {
    pub(crate) fn of(name: Option<&str>) -> Self {
        match name {
            Some("keyresult") => Self::Off,
            Some("keyresult-nodefault") => Self::NoDefault,
            Some("keyresult-first") => Self::First,
            Some("keyresult-late") => Self::Late,
            Some("keyresult-undef") => Self::Undef,
            _ => Self::None,
        }
    }
}

impl Model {
    /// The one String constant of `strs` a run is keyed by. A switch compares
    /// constants; a keyed run (`keyed`: no labels) reads and writes by a
    /// constant or a known prefix. A span holds two members or more
    /// (`strs_span`).
    pub(super) fn key_const(&self, strs: crate::model::StrSet, keyed: bool) -> Option<u32> {
        if strs < crate::model::STRS_SET0 {
            return None;
        }
        match self.str_atoms(strs) {
            &[x] if self.atom_infix(x).is_none()
                && self.atom_span(x).is_none()
                && self.atom_suffix(x).is_none()
                && (self.atom_excl(x).is_none() || self.atom_pfx_excl(x).is_some())
                && (self.atom_prefix(x).is_none() || keyed) =>
            {
                Some(x)
            }
            _ => None,
        }
    }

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
        if s.ret_key {
            return self.ret_val(call, f, j);
        }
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
        // Rule R-KEY-RUN: the one part of a key argument (several:
        // `switch_vals`).
        if let Some(j) = self.key_param(f) {
            return match self.key_vals(call, f, j).as_slice() {
                &[one] => one,
                _ => RunVal::Any,
            };
        }
        let s = &self.sum.of[&f];
        let n = &self.nodes[a as usize];
        // Rule M1: exactly one string constant, nothing else.
        if s.called.is_none() {
            if n.prim != crate::model::prim::STR || !n.pts.is_empty() {
                return RunVal::Any;
            }
            let keyed = s.switch.as_ref().is_some_and(|w| w.1.is_empty());
            return self
                .key_const(n.strs, keyed)
                .filter(|&x| self.run_text(call, f, x))
                .map_or(RunVal::Any, RunVal::Atom);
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

    /// Rule R-KEY-RESULT: the run of `f` (`Summary::ret_key`) for argument
    /// `j` of `call`: one String constant, or `undefined` alone. An absent
    /// argument is `undefined` (ECMA-262 10.2.11 binds the formals
    /// by 8.6.3, which gives a formal past the end of the list
    /// `undefined`); a spread may fill any position and takes the shared
    /// run, as does every other value. In the run of `undefined` the
    /// parameter holds `undefined`, so a default value enters by its own
    /// rule (8.6.3: the initializer runs for `undefined` and nothing else),
    /// and in the run of a constant that rule never fires.
    ///
    /// These runs end as those of rules M1 and M3 do: the constants are
    /// texts older than the solve (`run_text`; `ret_sum_param` asks for a
    /// sum, so `f` is no leaf), and `undefined` adds one run per context.
    fn ret_val(&self, call: CallId, f: FnIdx, j: u32) -> RunVal {
        use crate::model::prim::{STR, UNDEF};
        let c = &self.calls[call as usize];
        if !c.spread.is_empty() {
            return RunVal::Any;
        }
        let undef = match self.ret_key_sabotage {
            // Wrong fact: `undefined` is taken for the empty text.
            RetKeySabotage::Undef => match self.atom_index.get("") {
                Some(&x) => RunVal::Atom(x),
                None => RunVal::Any,
            },
            _ => RunVal::Prim(UNDEF),
        };
        let Some(&a) = c.args.get(j as usize) else {
            return undef;
        };
        let n = &self.nodes[a as usize];
        if !n.pts.is_empty() {
            return RunVal::Any;
        }
        match n.prim {
            UNDEF => undef,
            STR => {
                if self.ret_key_sabotage == RetKeySabotage::First
                    && n.strs >= crate::model::STRS_SET0
                    && let &[x, _, ..] = self.str_atoms(n.strs)
                {
                    return RunVal::Atom(x);
                }
                self.key_const(n.strs, false)
                    .filter(|&x| self.run_text(call, f, x))
                    .map_or(RunVal::Any, RunVal::Atom)
            }
            _ => RunVal::Any,
        }
    }

    /// Rule R-KEY-PROGTEXT: may the String entry `a` open a run of `f` of its
    /// own for `call` (rules M1 and M3)? A constant may when its atom is older
    /// than the solve. A run copies its body, so a `+` in it is a new `+`
    /// whose text is new too: were that text a run key, `f(p) { f(p + "_") }`
    /// would open a run per level without end. The atoms older than the solve
    /// are a finite set, fixed before its first step, so these runs are finite
    /// and the choice does not depend on the worklist order. Every other
    /// argument takes the shared run, which receives it by the normal edge
    /// (`wire_call`): the value is joined there, never lost (ECMA-262
    /// 10.2.11 binds the parameter to the argument, whichever run stands for
    /// the call).
    ///
    /// An entry with a known prefix and suffix is always spelled by the
    /// solve, and its parts may come from made texts (`q + x` starts with
    /// what `q` holds), so it is no exception by itself: it opens a run when
    /// both parts are such older texts. The excluded characters are a set
    /// over ASCII, finite as well.
    ///
    /// Any text may open a run of a body that calls nothing, creates nothing
    /// and makes no text (`runs_end`), for a call of the program text: a
    /// registry's `get(k) { return o[k] }` under `type + ":" + i`.
    fn run_text(&self, call: CallId, f: FnIdx, a: crate::model::Atom) -> bool {
        let old = |x: crate::model::Atom| (x as usize) < self.sum.n_prog_atoms;
        if old(a) || self.text_sabotage == Some("keyprogtext") || self.runs_end(call, f) {
            return true;
        }
        let text = |t: &str| t.is_empty() || self.atom_index.get(t).is_some_and(|&x| old(x));
        self.atom_prefix(a).is_some_and(text)
            && self.atom_pfx_excl(a).is_none_or(|(_, _, s)| text(s))
    }

    /// Rule R-KEY-PROGTEXT: a run of `f` for `call` leads to no further run
    /// by a made text. The body
    ///
    /// - holds no call and creates no closure and no object, so a copy of it
    ///   holds no call of the program text and nothing a context is made for;
    /// - holds no rule that makes a String or a computed Number
    ///   (`Cons::makes_text`): what a run returns, stores, throws or passes on
    ///   it was given, or read.
    ///
    /// `call` is a call of the program text or an instance's copy of one, not
    /// a call the solver made (a getter, a setter, a trap, a conversion, a
    /// callback of a built-in): those take only `run_text`'s older texts.
    ///
    /// Why the runs are finite. Call the runs this test admits leaf runs. All
    /// other runs are finite: their keys are sites, object tokens, layouts,
    /// functions and older texts (`SumState::inst_key`), and a leaf run adds
    /// none of these. So the copies of text-making rules are finite too,
    /// as none is in a leaf run, and each makes finitely many texts: past
    /// its bound a `+` gives a known prefix or suffix, never a longer one
    /// (`plus_strs`, R-CONCAT). So the texts are finite, and with them the
    /// leaf runs, at most one per text and context. The way a text comes back
    /// does not matter: a result, a field, a global, a captured variable, a
    /// thrown value, another leaf. Nor does the end it grows at. A function a
    /// leaf run reaches without a call (a getter, a setter, a conversion) has
    /// its own runs, which are among the finite ones; a leaf run is in no key
    /// of theirs. Proxy traps are the exception: they run per key
    /// (`SumState::trap_shape`), whoever makes the access, and this test does
    /// not bound them.
    fn runs_end(&self, call: CallId, f: FnIdx) -> bool {
        ((call as usize) < self.sum.n_prog || self.sum.tmpl_of.contains_key(&call))
            && self.sum.of.get(&f).is_some_and(|s| {
                s.calls.is_empty()
                    && s.closures.is_empty()
                    && s.births.is_empty()
                    && (self.text_sabotage == Some("keyprogleaf")
                        || !s.cons.iter().any(|(_, c)| c.makes_text()))
            })
    }

    /// Rule M1: the string constants `call` passes to `f`'s switched
    /// parameter (a switch with case labels) when the argument holds two or
    /// more of them, or one and other primitives, and no object and no
    /// string of unknown or prefix-only value, and no text the solve made
    /// (`run_text`: the shared run takes them all); else none. A switch compares
    /// with ===: each constant selects its own clauses, every other
    /// primitive none of them (`RunVal::Prim`: one run for those).
    pub(crate) fn switch_vals(&mut self, call: CallId, f: FnIdx) -> Vec<RunVal> {
        if call == NO_NODE {
            return Vec::new();
        }
        // Rule R-KEY-RUN: a run per part of a key argument.
        if let Some(j) = self.key_param(f) {
            let v = self.key_vals(call, f, j);
            return if v.len() < 2 { Vec::new() } else { v };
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
        if xs
            .iter()
            .any(|&x| self.atom_is_mark(x) || !self.run_text(call, f, x))
        {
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
        // Rule R-KEY-RUN: a call with a run per part of its key argument is
        // judged once, not once per run it has: does each part it holds
        // have its run? A bind that changes an argument asks for another
        // settle.
        let mut parted: FxHashMap<(CallId, Tok, Option<Tok>, u16), Option<bool>> =
            FxHashMap::default();
        for r in runs {
            let (call, ft, x, prim, val) = r;
            let k = (call, ft, x, prim);
            if rebound.contains(&k) {
                continue;
            }
            if val != RunVal::Any
                && let Some(j) = self.key_param(self.tok_fn(ft))
            {
                let has_runs = *parted.entry(k).or_insert_with(|| {
                    let had: FxHashSet<RunVal> = bound[&k].iter().copied().collect();
                    match self.called_val(call, self.tok_fn(ft)) {
                        RunVal::Any => {
                            let v = self.key_vals(call, self.tok_fn(ft), j);
                            (!v.is_empty()).then(|| v.iter().all(|p| had.contains(p)))
                        }
                        one => Some(had.contains(&one)),
                    }
                });
                match has_runs {
                    _ if self.key_sabotage == KeySabotage::Settled => keep.push(r),
                    Some(true) => keep.push(r),
                    // The runs of the parts it holds now (each recorded
                    // again by the bind); no part: the shared run.
                    _ => {
                        keep.retain(|q: &(CallId, Tok, Option<Tok>, u16, RunVal)| {
                            (q.0, q.1, q.2, q.3) != k
                        });
                        rebound.insert(k);
                        self.bind_layout_run(call, ft, x, prim, has_runs.is_some());
                        more = true;
                    }
                }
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
            } else if now == val || self.ret_key_sabotage == RetKeySabotage::Late {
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
