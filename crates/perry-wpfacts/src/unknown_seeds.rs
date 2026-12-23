//! Unknown seeds (diagnostic only): where the solver's unknown value (⊤)
//! is BORN, before it spreads.
//!
//! `PERRY_FACTS_STOP_AT_UNKNOWN=<n>`: the solve stops when the n-th seed
//! is born (`1` = the first) and prints one block; the process exits with
//! code 88 ([`EXIT_CODE`]). `PERRY_FACTS_UNKNOWN_SEEDS=1`: the solve runs to
//! its end and prints every seed once, in the order they were born, each
//! with its reach, then the seeds by reason id and the top 20 by reach. Both
//! may be set (a list of the seeds before the stop is then not printed: the
//! stop exits first). Unset: `Model::stop_top` is `None` (as without
//! `PERRY_FACTS_STOP_ON_TOP`) and none of this runs; nothing here is read by
//! a fact.
//!
//! `perry compile --facts dev` (`--facts-stop-at N`, `--facts-list-unknown`,
//! `PERRY_FACTS_MODE=dev`) is this same mechanism: the driver sets these two
//! variables (`program_facts::configure`), and a run with either variable
//! set gets the rest of dev mode too (no budget, no cache).
//!
//! A seed is a rule or a model that makes ⊤ from nothing unknown: the result
//! of a builtin or import the solver has no model for, a value handed to
//! code it does not model, a rule whose input holds no ⊤ yet, a marker, or
//! the solver's own limit (an intrinsic handed to unknown code past
//! `PRECISE_HANDED_INTRINSICS` joins the unknown: reason
//! `limit.handed-intrinsics`). Everything else is propagation: a copy of a
//! node that holds ⊤, an escape into a ⊤ callee, an origin bound
//! `TopBound::Propagated`. Propagation carries the seed of what sent it
//! (`Seeds::of_node`, `Seeds::of_tok`, `Seeds::sink`), so a later ⊤ is not
//! a new seed. One origin is one seed however many nodes it feeds.
//!
//! Reason ids (stable, by mechanism; the text after `why:` is the solver's
//! own words for the case):
//! - `origin.<solver module>`: an unmodeled value (`add_top`, `top_val`,
//!   `top_src`, `raise_top`), e.g. `origin.builtins/call_effects/unknown`.
//! - `rule.<rule kind>`: a rule made ⊤ while its input held none.
//! - `escape.unmodeled` / `sink.unmodeled`: a value handed to code the
//!   solver does not model, with no unknown value in charge.
//! - `marker`: a marker that reads as ⊤ made with no unknown in charge.
//! - `realm.held`: unknown code (interpreted code, a held realm) holds
//!   every intrinsic; what it receives later with no other seed in charge
//!   is this seed's.
//! - `limit.handed-intrinsics`: the solver's limit (a solver defect).
//! - `untraced.<module>`: a propagation whose unknown input the diagnostic
//!   could not trace to a seed (a gap of this diagnostic, shown).
//!
//! Reach (list mode) = the refused read/call/store sites (the facts
//! ledger's definition: verdict No, or a store that adds a key) whose
//! earliest-born unknown cause is the seed: the seed of the receiver node's
//! ⊤ and the seeds that escaped the receiver tokens. "Sites that only this
//! seed blocks" is not printed: a node or token records only its FIRST
//! seed, so whether a site would be proven without a seed needs a re-solve
//! (cut the seed, solve again).
//!
//! Worked example (`app.ts`):
//! ```text
//! const cfg = JSON.parse(process.argv[2]);
//! console.log(cfg.port);
//! ```
//! `PERRY_FACTS_STOP_AT_UNKNOWN=1 perry compile app.ts` prints
//! ```text
//! UNKNOWN SEED #1 reason=origin.builtins/loads
//!   why:      <the solver's words: what has no model>
//!   site:     app.ts:1:13
//!   source:   const cfg = JSON.parse(process.argv[2]);
//!   solver:   crates/perry-wpfacts/src/builtins/loads.rs:<line>
//!   receives: <the node it is first stored in>
//! ```
//! and exits 88; `PERRY_FACTS_STOP_AT_UNKNOWN=2` prints the next one,
//! `PERRY_FACTS_UNKNOWN_SEEDS=1` prints `SEED #k reach=.. reason=..` lines.

use crate::model::{Cons, Model, NodeId, Tok, NO_NODE, TOP};
use crate::pts::{FxHashMap, FxHashSet};
use crate::topstop::NOPOS;
use std::panic::Location;

/// The exit code of `PERRY_FACTS_STOP_AT_UNKNOWN` (86 and 87 are
/// `PERRY_FACTS_STOP_ON_TOP` / `PERRY_FACTS_STOP_ON_ANYKEY`).
pub const EXIT_CODE: i32 = 88;

type Loc = &'static Location<'static>;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Key {
    Val(NodeId),
    Origin(Loc, (u32, u32)),
    Rule(NodeId, u32),
    Esc(u32, NodeId),
    Sink(u32, NodeId),
    Marker(Loc, Tok),
    Limit,
    Untraced(Loc, (u32, u32)),
    Direct(Loc, (u32, u32)),
    Realm,
}

struct Cand {
    id: String,
    why: String,
    site: (u32, u32),
    solver: Loc,
    /// Creation number (1-based), 0 until the seed first makes ⊤.
    num: u32,
    receives: String,
}

#[derive(Default)]
pub(crate) struct Seeds {
    stop_at: u64,
    list: bool,
    capture: bool,
    cands: Vec<Cand>,
    by_key: FxHashMap<Key, u32>,
    order: Vec<u32>,
    /// The seed of each node's first ⊤.
    of_node: FxHashMap<NodeId, u32>,
    /// The seed of each token's first escape (or writer mark).
    of_tok: FxHashMap<Tok, u32>,
    /// The seed that made a node a sink (TopSink / `sink_node`).
    sink: FxHashMap<NodeId, u32>,
    /// Seed of each escape in progress (beside `StopTop::esc`).
    esc: Vec<u32>,
    /// The `add_top` / `raise_top` running: its caller and its bound.
    pub(crate) why_at: Option<Loc>,
    pub(crate) propagated: bool,
    /// ⊤ holders (`top_val`) whose bound is `TopBound::Propagated`.
    pub(crate) prop_vals: FxHashSet<NodeId>,
    /// The seed that made unknown code hold the realm (`hold_realm`).
    realm: Option<u32>,
    /// The seed of each function's first escape: unknown code calls it, so
    /// its parameters and `this` hold that seed's values.
    of_fn: FxHashMap<crate::model::FnIdx, u32>,
    /// The escaped function whose parameters / `this` are being made
    /// unknown (`seed_fn_enter`).
    fn_scope: Option<crate::model::FnIdx>,
    done: bool,
}

thread_local! {
    /// Tests: (stop at, list) for the next solves on this thread; the
    /// blocks / lines are captured instead of printed (no exit).
    static CAPTURE: std::cell::RefCell<Option<(u64, bool, Vec<String>)>> =
        const { std::cell::RefCell::new(None) };
}

/// Tests: the next solves run the seed diagnostic (`stop_at` 0 = no stop)
/// and capture its output.
pub fn capture(stop_at: u64, list: bool) {
    CAPTURE.with_borrow_mut(|c| *c = Some((stop_at, list, Vec::new())));
}

/// Tests: what the diagnostic printed since `capture`, and switch it off.
pub fn take_captured() -> Vec<String> {
    CAPTURE
        .with_borrow_mut(|c| c.take())
        .map(|c| c.2)
        .unwrap_or_default()
}

fn emit(capture: bool, s: String) {
    if capture {
        CAPTURE.with_borrow_mut(|c| {
            if let Some(c) = c.as_mut() {
                c.2.push(s);
            }
        });
    } else {
        eprint!("{s}");
    }
}

/// The solver module of `l` (`gen/glue` for `.../src/gen/glue.rs`).
fn module(l: Loc) -> &'static str {
    let f = l.file();
    let f = f.rsplit_once("perry-wpfacts/src/").map_or(f, |(_, r)| r);
    f.strip_suffix(".rs").unwrap_or(f)
}

/// A program path, short: from its last `node_modules/` on.
fn short_path(s: &str) -> String {
    match s.rfind("node_modules/") {
        Some(i) => s[i..].to_string(),
        None => s.to_string(),
    }
}

fn one_line(s: &str, max: usize) -> String {
    let s = s.replace(['\n', '\r', '\t'], " ");
    if s.chars().count() > max {
        let t: String = s.chars().take(max).collect();
        format!("{t}...")
    } else {
        s
    }
}

impl Seeds {
    pub(crate) fn from_env() -> Option<Box<Seeds>> {
        if let Some((stop_at, list)) = CAPTURE.with_borrow(|c| c.as_ref().map(|c| (c.0, c.1))) {
            return Some(Box::new(Seeds {
                stop_at,
                list,
                capture: true,
                ..Default::default()
            }));
        }
        let stop_at = match std::env::var("PERRY_FACTS_STOP_AT_UNKNOWN") {
            Ok(v) if !v.is_empty() => match v.parse::<u64>() {
                Ok(n) if n >= 1 => n,
                _ => {
                    eprintln!("PERRY_FACTS_STOP_AT_UNKNOWN: a seed number >= 1 (got {v:?})");
                    std::process::exit(2);
                }
            },
            _ => 0,
        };
        let list = std::env::var("PERRY_FACTS_UNKNOWN_SEEDS").ok().as_deref() == Some("1");
        if stop_at == 0 && !list {
            return None;
        }
        Some(Box::new(Seeds {
            stop_at,
            list,
            ..Default::default()
        }))
    }
}

impl Model {
    fn seeds(&self) -> Option<&Seeds> {
        self.stop_top.as_ref().and_then(|s| s.seeds.as_deref())
    }

    fn seeds_mut(&mut self) -> Option<&mut Seeds> {
        self.stop_top.as_mut().and_then(|s| s.seeds.as_deref_mut())
    }

    pub(crate) fn seeds_on(&self) -> bool {
        self.seeds().is_some()
    }

    fn holds_top(&self, n: NodeId) -> bool {
        n != NO_NODE
            && (n as usize) < self.nodes.len()
            && self.nodes[n as usize].pts.contains_tok(TOP)
    }

    /// The seed in charge of what runs now: the escape in progress, else
    /// the running rule's node (its ⊤, or the sink it is), else the sender.
    fn seed_in_charge(&self) -> Option<u32> {
        let st = self.stop_top.as_ref()?;
        let s = st.seeds.as_deref()?;
        if let Some(&c) = s.esc.last() {
            return Some(c);
        }
        if let Some((rn, _)) = st.rule {
            if self.holds_top(rn) {
                if let Some(&c) = s.of_node.get(&rn) {
                    return Some(c);
                }
            }
            if let Some(&c) = s.sink.get(&rn) {
                return Some(c);
            }
        }
        let src = self.cur_src;
        if self.holds_top(src) {
            if let Some(&c) = s.of_node.get(&src) {
                return Some(c);
            }
        }
        None
    }

    fn seed_cand(
        &mut self,
        key: Key,
        make: impl FnOnce(&Self) -> (String, String, (u32, u32), Loc),
    ) -> u32 {
        if let Some(&c) = self.seeds().and_then(|s| s.by_key.get(&key)) {
            return c;
        }
        let (id, why, site, solver) = make(self);
        let s = self.seeds_mut().unwrap();
        let c = s.cands.len() as u32;
        s.cands.push(Cand {
            id,
            why,
            site,
            solver,
            num: 0,
            receives: String::new(),
        });
        s.by_key.insert(key, c);
        c
    }

    /// Seed `c` makes ⊤ in what `receives` names: the first time, it gets
    /// its creation number (and the stop runs).
    fn seed_use(&mut self, c: u32, receives: impl FnOnce(&Self) -> String) {
        let Some(s) = self.seeds() else {
            return;
        };
        if s.done || s.cands[c as usize].num != 0 {
            return;
        }
        let r = receives(self);
        let s = self.seeds_mut().unwrap();
        s.order.push(c);
        let num = s.order.len() as u32;
        let cand = &mut s.cands[c as usize];
        cand.num = num;
        cand.receives = r;
        if num as u64 == s.stop_at {
            s.done = true;
            self.seed_stop(c);
        }
    }

    fn seed_block_line(&self, c: u32) -> String {
        let s = self.seeds().unwrap();
        let k = &s.cands[c as usize];
        format!(
            "reason={} site={} solver={}:{} why={}",
            k.id,
            short_path(&self.pos_text(k.site)),
            k.solver.file(),
            k.solver.line(),
            one_line(&k.why, 200)
        )
    }

    fn seed_stop(&mut self, c: u32) {
        let s = self.seeds().unwrap();
        let k = &s.cands[c as usize];
        let mut b = format!("UNKNOWN SEED #{} reason={}\n", k.num, k.id);
        b.push_str(&format!("  why:      {}\n", one_line(&k.why, 400)));
        b.push_str(&format!(
            "  site:     {}\n",
            short_path(&self.pos_text(k.site))
        ));
        if k.site != NOPOS {
            if let Some(l) = self.source_line(k.site) {
                b.push_str(&format!("  source:   {}\n", one_line(l.trim(), 200)));
            }
        }
        b.push_str(&format!(
            "  solver:   {}:{}\n",
            k.solver.file(),
            k.solver.line()
        ));
        b.push_str(&format!("  receives: {}\n", one_line(&k.receives, 300)));
        for (i, &e) in s.order.iter().enumerate().take(s.order.len() - 1) {
            b.push_str(&format!(
                "  before #{}: {}\n",
                i + 1,
                self.seed_block_line(e)
            ));
        }
        let capture = s.capture;
        emit(capture, b);
        if !capture {
            std::process::exit(EXIT_CODE);
        }
    }

    /// ⊤ arrived in `n` by an edge copy from `src`, which holds it.
    pub(crate) fn seed_copied(&mut self, n: NodeId, src: NodeId) {
        let Some(s) = self.seeds_mut() else {
            return;
        };
        if let Some(&c) = s.of_node.get(&src) {
            s.of_node.entry(n).or_insert(c);
        }
    }

    /// ⊤ was made in `n` (`top_created`'s classification): `seed` is true
    /// for its class S (no input holds ⊤), `named` the topval sender,
    /// `why` its words, `rule` the rule that runs, `pos` the operation's
    /// program position, `at` the solver line.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn seed_made(
        &mut self,
        n: NodeId,
        seed: bool,
        named: Option<(NodeId, Loc)>,
        why: &str,
        rule: Option<(NodeId, Cons)>,
        pos: (u32, u32),
        at: Loc,
    ) {
        let Some(s) = self.seeds() else {
            return;
        };
        if s.of_node.contains_key(&n) {
            return;
        }
        let prop = match named {
            Some((v, _)) => s.prop_vals.contains(&v),
            None => s.propagated,
        };
        let why_at = s.why_at;
        let mut c = None;
        if !seed || prop {
            c = self.seed_in_charge().or_else(|| self.seed_of_escaped_fn(n));
        }
        let c = match c {
            Some(c) => c,
            None if (!seed || prop) => {
                let l = why_at.unwrap_or(at);
                self.seed_cand(Key::Untraced(l, pos), |_| {
                    (
                        format!("untraced.{}", module(l)),
                        format!("{why} (propagation whose unknown input is not traced)"),
                        pos,
                        l,
                    )
                })
            }
            None => match (named, why_at, rule) {
                (Some((v, l)), _, _) => self.seed_cand(Key::Val(v), |_| {
                    (format!("origin.{}", module(l)), why.to_string(), pos, l)
                }),
                (None, Some(l), _) => self.seed_cand(Key::Origin(l, pos), |_| {
                    (format!("origin.{}", module(l)), why.to_string(), pos, l)
                }),
                (None, None, Some((rn, k))) => {
                    let ci = self.stop_top.as_ref().unwrap().rule_ci;
                    self.seed_cand(Key::Rule(rn, ci), |_| {
                        (format!("rule.{}", k.kind_name()), why.to_string(), pos, at)
                    })
                }
                (None, None, None) => self.seed_cand(Key::Direct(at, pos), |_| {
                    (format!("direct.{}", module(at)), why.to_string(), pos, at)
                }),
            },
        };
        self.seeds_mut().unwrap().of_node.insert(n, c);
        self.seed_use(c, |m| m.node_words(n));
    }

    /// A node of a function unknown code calls (its parameters, `this`):
    /// the seed that escaped the function, else the one that holds the
    /// realm (interpreted code may call anything).
    fn seed_of_escaped_fn(&self, n: NodeId) -> Option<u32> {
        let s = self.seeds()?;
        let f = s.fn_scope.unwrap_or_else(|| {
            self.node_fn
                .get(n as usize)
                .copied()
                .unwrap_or(crate::model::NO_FN)
        });
        s.of_fn
            .get(&f)
            .copied()
            .or(s.realm.filter(|_| self.realm_held))
    }

    /// An escape of `t` for `reason` starts (`escape_at`): its seed is the
    /// one in charge, else the escape itself (code the solver does not
    /// model receives `t`).
    #[track_caller]
    pub(crate) fn seed_escape_enter(&mut self, t: Tok, reason: u32, sink: NodeId) {
        if !self.seeds_on() {
            return;
        }
        let realm = self
            .seeds()
            .and_then(|s| s.realm)
            .filter(|_| self.realm_held);
        let c = match self.seed_in_charge().or(realm) {
            Some(c) => c,
            None => {
                let pos = self.stop_top.as_ref().unwrap().cur_pos();
                let at: Loc = Location::caller();
                self.seed_cand(Key::Esc(reason, sink), |m| {
                    (
                        "escape.unmodeled".to_string(),
                        format!(
                            "value handed to code the solver does not model: {} ({})",
                            m.reasons.get(reason as usize).map_or("?", |s| s.as_str()),
                            m.tok_words(t)
                        ),
                        pos,
                        at,
                    )
                })
            }
        };
        self.seeds_mut().unwrap().esc.push(c);
    }

    pub(crate) fn seed_escape_leave(&mut self) {
        if let Some(s) = self.seeds_mut() {
            s.esc.pop();
        }
    }

    /// `t` is marked escaped (or, `writer`, writable by unknown code):
    /// its seed is the escape in progress. `limit`: the solver's own limit
    /// made the mark (`PRECISE_HANDED_INTRINSICS`).
    #[track_caller]
    pub(crate) fn seed_tok(&mut self, t: Tok, limit: bool) {
        let Some(s) = self.seeds() else {
            return;
        };
        if s.of_tok.contains_key(&t) {
            return;
        }
        let c = if limit {
            let pos = self.stop_top.as_ref().unwrap().cur_pos();
            let at: Loc = Location::caller();
            self.seed_cand(Key::Limit, |_| {
                (
                    "limit.handed-intrinsics".to_string(),
                    "solver limit: more intrinsics handed to unknown code than PRECISE_HANDED_INTRINSICS; past it every intrinsic handed there is writable under any key".to_string(),
                    pos,
                    at,
                )
            })
        } else {
            match self.seed_in_charge() {
                Some(c) => c,
                None => return,
            }
        };
        if let crate::model::TokKind::Func(f, _) = self.toks[t as usize] {
            self.seeds_mut().unwrap().of_fn.entry(f).or_insert(c);
        }
        self.seeds_mut().unwrap().of_tok.insert(t, c);
        self.seed_use(c, |m| format!("token {}", m.tok_words(t)));
    }

    /// A marker that reads as ⊤ is made for `t` (`top_marker_created`).
    pub(crate) fn seed_marker(&mut self, t: Tok, what: &str, at: Loc) {
        let Some(s) = self.seeds() else {
            return;
        };
        if s.of_tok.contains_key(&t) {
            return;
        }
        let c = match self.seed_in_charge() {
            Some(c) => c,
            None => {
                let pos = self.stop_top.as_ref().unwrap().cur_pos();
                self.seed_cand(Key::Marker(at, t), |_| {
                    ("marker".to_string(), what.to_string(), pos, at)
                })
            }
        };
        self.seeds_mut().unwrap().of_tok.insert(t, c);
        self.seed_use(c, |m| format!("token {}", m.tok_words(t)));
    }

    /// `n` becomes a sink (everything reaching it escapes, `reason`); with
    /// `install` false a TopSink rule is attached to it (the seed in
    /// charge, if any, owns what it escapes later).
    #[track_caller]
    pub(crate) fn seed_sink(&mut self, n: NodeId, reason: u32, install: bool) {
        let Some(s) = self.seeds() else {
            return;
        };
        if s.sink.contains_key(&n) {
            return;
        }
        let realm = self
            .seeds()
            .and_then(|s| s.realm)
            .filter(|_| self.realm_held);
        let c = match self.seed_in_charge().or(realm) {
            Some(c) => c,
            None if !install => return,
            None => {
                let pos = self.stop_top.as_ref().unwrap().cur_pos();
                let at: Loc = Location::caller();
                self.seed_cand(Key::Sink(reason, n), |m| {
                    (
                        "sink.unmodeled".to_string(),
                        format!(
                            "every value reaching {} is handed to code the solver does not model: {}",
                            m.node_words(n),
                            m.reasons.get(reason as usize).map_or("?", |s| s.as_str())
                        ),
                        pos,
                        at,
                    )
                })
            }
        };
        self.seeds_mut().unwrap().sink.insert(n, c);
    }

    /// Reach: the earliest-born seed among a refused site's causes (its
    /// receiver's ⊤ and its receiver tokens' escapes).
    pub(crate) fn seed_of_site(&self, toks: &[Tok], top_recv: NodeId) -> Option<u32> {
        let s = self.seeds()?;
        let mut best: Option<(u32, u32)> = None;
        let mut see = |c: u32| {
            let k = s.cands[c as usize].num;
            if k != 0 && best.is_none_or(|(b, _)| k < b) {
                best = Some((k, c));
            }
        };
        if toks.contains(&TOP) {
            if let Some(&c) = s.of_node.get(&top_recv) {
                see(c);
            }
        }
        for t in toks {
            if let Some(&c) = s.of_tok.get(t) {
                see(c);
            }
        }
        best.map(|(_, c)| c)
    }

    /// List mode: the seeds in creation order with reach, by reason id,
    /// and the top 20 by reach. `reach[c]` per candidate; `refused` /
    /// `untraced`: refused sites, and those with no seed among their causes.
    pub(crate) fn seeds_report(
        &self,
        reach: &[u64],
        refused: u64,
        untraced: u64,
        mut plain: Vec<(String, u64, String)>,
    ) {
        let Some(s) = self.seeds() else {
            return;
        };
        if !s.list {
            if s.stop_at != 0 && !s.done {
                emit(
                    s.capture,
                    format!(
                        "UNKNOWN SEEDS: the solve made {} seeds, no seed #{}\n",
                        s.order.len(),
                        s.stop_at
                    ),
                );
            }
            return;
        }
        let r = |c: u32| reach.get(c as usize).copied().unwrap_or(0);
        let mut b = format!(
            "UNKNOWN SEEDS: {} seeds; {} refused sites, {} traced to a seed, {} with no unknown cause recorded\n",
            s.order.len(),
            refused,
            refused - untraced,
            untraced
        );
        for (i, &c) in s.order.iter().enumerate() {
            b.push_str(&format!(
                "SEED #{} reach={} {} receives={}\n",
                i + 1,
                r(c),
                self.seed_block_line(c),
                one_line(&s.cands[c as usize].receives, 160)
            ));
        }
        let mut by: FxHashMap<&str, (u64, u64)> = Default::default();
        for &c in &s.order {
            let e = by.entry(s.cands[c as usize].id.as_str()).or_default();
            e.0 += 1;
            e.1 += r(c);
        }
        let mut v: Vec<_> = by.into_iter().collect();
        v.sort_by(|a, b| {
            b.1 .1
                .cmp(&a.1 .1)
                .then(b.1 .0.cmp(&a.1 .0))
                .then(a.0.cmp(b.0))
        });
        for (id, (n, rr)) in v {
            b.push_str(&format!("SEEDCLASS {id} seeds={n} reach={rr}\n"));
        }
        let mut top: Vec<u32> = s.order.clone();
        top.sort_by(|&a, &b| {
            r(b).cmp(&r(a))
                .then(s.cands[a as usize].num.cmp(&s.cands[b as usize].num))
        });
        for &c in top.iter().take(20) {
            b.push_str(&format!(
                "SEEDTOP #{} reach={} {}\n",
                s.cands[c as usize].num,
                r(c),
                self.seed_block_line(c)
            ));
        }
        // The refused sites no unknown explains, by verdict text.
        plain.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        for (why, n, ex) in plain.iter().take(25) {
            b.push_str(&format!(
                "NOSEED {n} {} e.g. {}\n",
                one_line(why, 160),
                one_line(ex, 160)
            ));
        }
        b.push_str("UNKNOWN SEEDS NOTE: reach = refused sites whose earliest-born unknown cause is the seed; sites only one seed blocks are not computed (a node or token records its first seed only: that needs a re-solve without the seed)\n");
        emit(s.capture, b);
    }

    /// The number of seed candidates (reach is indexed by them).
    pub(crate) fn seed_cands(&self) -> usize {
        self.seeds().map_or(0, |s| s.cands.len())
    }
}

impl Model {
    /// Unknown code now holds the realm (`hold_realm`, interpreted code):
    /// the seed in charge did it, else the hold is a seed (`realm.held`).
    /// What unknown code then receives with no seed in charge is this one's.
    #[track_caller]
    pub(crate) fn seed_realm(&mut self, why: &str) {
        let Some(s) = self.seeds() else {
            return;
        };
        if s.realm.is_some() {
            return;
        }
        let c = match self.seed_in_charge() {
            Some(c) => c,
            None => {
                let pos = self.stop_top.as_ref().unwrap().cur_pos();
                let at: Loc = Location::caller();
                self.seed_cand(Key::Realm, |_| {
                    (
                        "realm.held".to_string(),
                        format!(
                            "unknown code holds the realm (every intrinsic it can reach): {why}"
                        ),
                        pos,
                        at,
                    )
                })
            }
        };
        self.seeds_mut().unwrap().realm = Some(c);
        self.seed_use(c, |_| "the realm (every intrinsic)".to_string());
    }
}

/// What `Model::seed_fn_enter` replaced, to restore.
pub(crate) type FnSaved = Option<Option<crate::model::FnIdx>>;

impl Model {
    /// Unknown code calls escaped function `f`: what its parameters and
    /// `this` now receive is the seed that escaped `f`.
    pub(crate) fn seed_fn_enter(&mut self, f: crate::model::FnIdx) -> FnSaved {
        let s = self.seeds_mut()?;
        Some(s.fn_scope.replace(f))
    }

    pub(crate) fn seed_fn_leave(&mut self, saved: FnSaved) {
        if let (Some(f), Some(s)) = (saved, self.seeds_mut()) {
            s.fn_scope = f;
        }
    }
}

/// What `Model::seed_origin_enter` replaced, to restore.
pub(crate) type OriginSaved = Option<(Option<Loc>, bool)>;

impl Model {
    /// An origin (`add_top`, `raise_top`) at solver line `at` runs; its
    /// bound is `TopBound::Propagated` when `propagated`.
    pub(crate) fn seed_origin_enter(&mut self, at: Loc, propagated: bool) -> OriginSaved {
        let s = self.seeds_mut()?;
        Some((
            std::mem::replace(&mut s.why_at, Some(at)),
            std::mem::replace(&mut s.propagated, propagated),
        ))
    }

    pub(crate) fn seed_origin_leave(&mut self, saved: OriginSaved) {
        if let (Some((w, p)), Some(s)) = (saved, self.seeds_mut()) {
            s.why_at = w;
            s.propagated = p;
        }
    }

    /// ⊤ holder `n` (`top_val`) holds a value unknown code already holds.
    pub(crate) fn seed_prop_val(&mut self, n: NodeId) {
        if let Some(s) = self.seeds_mut() {
            s.prop_vals.insert(n);
        }
    }
}
