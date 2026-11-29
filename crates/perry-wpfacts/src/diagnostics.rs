//! Observational dump data. Never add constraints, nodes, tokens or proof inputs here.
use crate::gen::{Fx, Gen};
use crate::model::*;
use crate::pts::FxHashMap;
use perry_hir::Expr;
use std::collections::{BTreeMap, BTreeSet};

mod collect;
mod keyread;
pub(crate) use collect::{collect, why_json};
mod keysnap;
pub(crate) use keyread::keyread;
pub(crate) use keysnap::keysnap_plan;
pub use keysnap::KeySnap;

#[derive(Default)]
pub(crate) struct Trace {
    pub census: Option<BirthCensus>,
    pub pred: BTreeMap<NodeId, (NodeId, String)>,
    pub contract_inputs: BTreeMap<NodeId, (String, String)>,
    pub seeds: BTreeMap<NodeId, String>,
    pub bound_origins: BTreeMap<u32, CallId>,
    pub source_calls: BTreeSet<CallId>,
    pub raw: BTreeMap<CallId, BTreeSet<Tok>>,
    pub builtins: BTreeMap<CallId, BTreeSet<String>>,
    /// The tokens whose `Model::escape` is running, innermost last.
    pub escaping: Vec<Tok>,
    /// The call whose transfer is running (`Model::diagnostic_callee`).
    pub cur_call: Option<CallId>,
    /// The node whose rule is being applied (`Model::apply_tokens`).
    pub cause_node: Option<NodeId>,
    /// Why each `TopSink` node sinks: the token whose escape made it, the
    /// call, and the function generation was walking.
    pub sink_by: BTreeMap<NodeId, SinkBy>,
    /// Each token's first escape (where it first became escaped).
    pub esc_first: BTreeMap<Tok, EscFirst>,
    /// EUC1 (dump only): each call bound to an unknown callee, with the callee node whose rule bound it.
    pub unknown_calls: BTreeMap<CallId, (Option<NodeId>, bool)>,
    /// Every (token, cause) of an escape attempt, taking effect or not.
    pub esc_causes: BTreeSet<(Tok, Cause)>,
    /// Every (function, transfer kind, cause) that reached a body, with the
    /// first call it was seen at.
    pub reach: BTreeMap<(FnIdx, &'static str, Cause), Option<CallId>>,
    /// A summary instance's fresh slot node -> the summary's own node of
    /// that slot: what an instance holds without a recorded predecessor it
    /// holds as its summary does.
    pub inst_orig: BTreeMap<NodeId, NodeId>,
    /// UEB census: the operation each parameter marker first escaped by
    /// (`Model::mark_escape_why`), and the stack of those running.
    pub esc_why: BTreeMap<Tok, (String, Option<NodeId>)>,
    pub esc_ctx: Vec<String>,
    /// UEB census: a stand-in function's parameter node its contract sinks
    /// (node, callee, index, reach key: `Some("")` the whole reach).
    pub stand_in_params: Vec<(NodeId, String, u32, Option<String>)>,
    /// `Model::top_predecessors`, built when a chain needs it.
    pub top_in: std::cell::OnceCell<FxHashMap<NodeId, Vec<NodeId>>>,
    /// ROOTS1: the escaped function whose entry run (unknown code calls
    /// it: `this`/parameters ⊤) is seeding, innermost last.
    pub seed_by: Vec<Tok>,
    /// ROOTS1: a ⊤ seed made while the escape of a token ran (an entry run
    /// of an escaped function, a field of an escaped object): that token.
    pub top_by: BTreeMap<NodeId, Tok>,
    /// ROOTS2: the escaped object a ⊤ seed is made into the fields of
    /// (`Model::add_top_held`): the seed is that object's escape's, also
    /// when it is made outside that escape (from the worklist).
    pub seed_holder: Vec<Tok>,
    /// ROOTS2: the callee token of each call bound to an unknown callee
    /// (`TOP` or an undescribed builtin function), first one per call.
    pub unknown_callee: BTreeMap<CallId, Tok>,
    /// ROOTS1: each entry run from unknown code: function -> (its token,
    /// reason, the escaping token that held it, if any).
    pub entry_runs: BTreeMap<FnIdx, (Tok, u32, Option<Tok>)>,
    /// ROOTS1: a throw region joined to ESCRAISE -> the escaped function.
    pub raise_by: BTreeMap<NodeId, Tok>,
    /// ROOTS1: a walk node joined to ESCACCESSORS -> the escaped holder.
    pub acc_src: BTreeMap<NodeId, Tok>,
    /// ROOTS1: a sunk node (`Model::sink_node`: what reaches it goes to
    /// unknown code) -> the node whose rule sank it (an unknown callee or
    /// receiver, a prototype chain holding ⊤).
    pub store_top: BTreeMap<NodeId, NodeId>,
}

/// Diagnostic data only; never consulted by ordinary facts.
#[derive(Default)]
pub(crate) struct BirthCensus {
    pub injections: BTreeSet<(
        NodeId,
        String,
        u32,
        String,
        NodeId,
        u32,
        Tok,
        u32,
        Option<(Tok, Atom)>,
    )>,
    pub top_edges: BTreeSet<(NodeId, NodeId)>,
    pub escapes: BTreeSet<(Tok, NodeId, u32, Tok, u32, Option<(Tok, Atom)>)>,
    pub sinks: BTreeSet<(NodeId, NodeId, u32, Tok, u32, Option<(Tok, Atom)>)>,
    /// (token, key, source node, call, parent, proto): `proto` is the prototype value node
    /// a `settle_native_given` write is made for (`NO_NODE` for every other write).
    pub writes: BTreeSet<(Tok, u32, NodeId, u32, Tok, NodeId)>,
    /// The operation that gave `t` the prototype `src` (`Model::given_prototype`): its cause node and call.
    pub given: BTreeMap<(Tok, NodeId), (NodeId, u32)>,
    /// The prototype whose delayed give `settle_native_given` is writing (census only).
    pub settling_proto: Option<NodeId>,
    pub reads: BTreeSet<(Tok, Atom, bool, u32)>,
    /// The receiver a missed intrinsic method call was looked up on, by call.
    pub read_origins: BTreeMap<u32, Tok>,
    pub pending_gate: Option<(Tok, Atom, bool, u32)>,
    pub active_gate: Option<(Tok, Atom)>,
    pub injecting: bool,
    pub suppress: Option<String>,
    pub suppressed: usize,
    /// The first write that opened each native-write gate (holder, key or
    /// `u32::MAX` for every key), in the order the solver opened them.
    pub openers: BTreeMap<(Tok, u32), Opener>,
    /// One clock for every census event that may cause a later one: gate
    /// openers, first ⊤ arrivals, first escapes. A cause chain follows
    /// strictly smaller numbers, so it ends at a seed, never in a loop.
    pub seq: u32,
    /// Each node's first ⊤ arrival (`birth-arrival`).
    pub arrivals: BTreeMap<NodeId, Arrival>,
    /// The node an injection (`add_top`/`add_tok`) is seeding, with the
    /// gate it replays: its arrival names no copy source.
    pub inject_at: Option<(NodeId, Option<(Tok, Atom)>)>,
    /// The store (site, receiver node) whose rule is running.
    pub store_ctx: Option<(u32, Option<NodeId>)>,
}

/// A node's first ⊤ (`birth-arrival`): the copy source it came from, or the
/// rule context of the injection that seeded it.
pub(crate) struct Arrival {
    pub seq: u32,
    pub src: NodeId,
    pub cause: NodeId,
    pub call: u32,
    pub parent: Tok,
    pub injected: bool,
    pub gate: Option<(Tok, Atom)>,
}

/// The write that first opened a gate (`birth-opener`).
pub(crate) struct Opener {
    pub seq: u32,
    pub what: String,
    pub site: u32,
    pub recv: NodeId,
    pub cause: NodeId,
    pub call: u32,
    pub parent: Tok,
    pub func: FnIdx,
}

impl BirthCensus {
    pub fn tick(&mut self) -> u32 {
        self.seq += 1;
        self.seq
    }
    pub fn node_gate(&mut self, n: NodeId) -> Option<(Tok, Atom)> {
        self.active_gate.or_else(|| {
            let (t, a, call, id) = self.pending_gate?;
            if !call && id == n {
                self.pending_gate = None;
                Some((t, a))
            } else {
                None
            }
        })
    }
}

impl Model {
    pub(crate) fn census_native_read(&mut self, t: Tok, a: Atom, miss: NativeMiss) {
        if !self.diagnostic.as_ref().is_some_and(|d| d.census.is_some()) {
            return;
        }
        let written = crate::builtins::census_native_written(self, t, a);
        let c = self.diagnostic.as_mut().unwrap().census.as_mut().unwrap();
        let (call, id) = match miss {
            NativeMiss::Load(n)
            | NativeMiss::Lookup(n, _)
            | NativeMiss::Global(n, _)
            | NativeMiss::Store(n, _) => (false, n),
            NativeMiss::Call(_, n) | NativeMiss::PrimCall(_, n) | NativeMiss::New(n) => (true, n),
        };
        if let NativeMiss::Call(origin, n) = miss {
            c.read_origins.insert(n, origin);
        }
        c.reads.insert((t, a, call, id));
        c.pending_gate = written.then_some((t, a, call, id));
    }
    /// The first write that opens gate (`t`, `k`): `note_native_write` for
    /// a builtin prototype, ⊤ or a namespace. A store names its site and
    /// receiver node; ordinary function-object fields open no global gate.
    pub(crate) fn census_opener(
        &mut self,
        t: Tok,
        k: Option<Atom>,
        what: &str,
        store: Option<(u32, Option<NodeId>)>,
    ) {
        let func = self.cur_fn;
        let Some(d) = self.diagnostic.as_mut() else {
            return;
        };
        let Some(c) = d.census.as_mut() else {
            return;
        };
        let key = (t, k.unwrap_or(u32::MAX));
        if c.openers.contains_key(&key) {
            return;
        }
        let (site, recv) = store.or(c.store_ctx).unwrap_or((u32::MAX, None));
        let seq = c.tick();
        c.openers.insert(
            key,
            Opener {
                seq,
                what: what.into(),
                site,
                recv: recv.unwrap_or(NO_NODE),
                cause: d.cause_node.unwrap_or(NO_NODE),
                call: d.cur_call.unwrap_or(u32::MAX),
                parent: d.escaping.last().copied().unwrap_or(u32::MAX),
                func,
            },
        );
    }
    /// The store rule's site while it notes a native write (census only).
    pub(crate) fn census_store_ctx(&mut self, ctx: Option<(u32, Option<NodeId>)>) {
        if let Some(c) = self.diagnostic.as_mut().and_then(|d| d.census.as_mut()) {
            c.store_ctx = ctx;
        }
    }
    pub(crate) fn census_native_write(&mut self, t: Tok, k: Option<Atom>) {
        let Some(d) = self.diagnostic.as_mut() else {
            return;
        };
        let Some(c) = d.census.as_mut() else {
            return;
        };
        c.writes.insert((
            t,
            k.unwrap_or(u32::MAX),
            d.cause_node.unwrap_or(NO_NODE),
            d.cur_call.unwrap_or(u32::MAX),
            d.escaping.last().copied().unwrap_or(u32::MAX),
            c.settling_proto.unwrap_or(NO_NODE),
        ));
    }
    /// The operation giving `t` the prototype `src`, the first time (census only).
    pub(crate) fn census_given(&mut self, t: Tok, src: NodeId) {
        let Some(d) = self.diagnostic.as_mut() else {
            return;
        };
        let Some(c) = d.census.as_mut() else {
            return;
        };
        c.given.entry((t, src)).or_insert((
            d.cause_node.unwrap_or(NO_NODE),
            d.cur_call.unwrap_or(u32::MAX),
        ));
    }
    /// What gave `t` the prototype `src`: (cause node, call), `None` when unrecorded.
    pub(crate) fn census_given_by(&self, t: Tok, src: NodeId) -> Option<(NodeId, u32)> {
        let c = self.diagnostic.as_ref()?.census.as_ref()?;
        c.given.get(&(t, src)).copied()
    }
    /// Mark the writes made next as the delayed give of `proto` (census only).
    pub(crate) fn census_settling(&mut self, proto: Option<NodeId>) {
        if let Some(c) = self.diagnostic.as_mut().and_then(|d| d.census.as_mut()) {
            c.settling_proto = proto;
        }
    }
}

/// The operation an event belongs to: a function body's (`Fn`), a token's
/// escape (`Tok`), or none known (`Unknown`).
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Cause {
    Fn(FnIdx),
    Tok(Tok),
    Unknown,
}

#[derive(Clone, Copy)]
pub(crate) struct SinkBy {
    pub by: Option<Tok>,
    pub call: Option<CallId>,
    pub gen_fn: FnIdx,
}

pub(crate) struct EscFirst {
    pub reason: u32,
    pub cause: Cause,
    pub call: Option<CallId>,
    pub node: Option<NodeId>,
    /// The census clock when this escape began (census only).
    pub seq: Option<u32>,
}

#[derive(Default)]
pub(crate) struct Capture {
    pub values: FxHashMap<usize, NodeId>,
    pub calls: FxHashMap<NodeId, CallId>,
    pub namespace_receivers: BTreeSet<NodeId>,
    sites: Vec<Site>,
}
struct Site {
    module: u32,
    function: FnIdx,
    start: u32,
    end: u32,
    kind: &'static str,
    key: String,
    origin: &'static str,
    receiver: Option<NodeId>,
    index: Option<NodeId>,
    callee: Option<NodeId>,
    result: NodeId,
    call: Option<CallId>,
    /// The HIR expression's address (`ledger::census` compares the
    /// recorded sites with the HIR).
    addr: usize,
}

impl Model {
    /// ROOTS1: unknown code calls escaped `ft` (an entry run): what its
    /// run seeds is that escape's.
    pub(crate) fn diagnostic_entry_begin(&mut self, ft: Tok, reason: u32) {
        if self.diagnostic.is_none() {
            return;
        }
        let f = self.tok_fn(ft);
        let d = self.diagnostic.as_mut().unwrap();
        let holder = d.escaping.iter().rev().find(|&&x| x != ft).copied();
        d.entry_runs.entry(f).or_insert((ft, reason, holder));
        d.seed_by.push(ft);
    }
    pub(crate) fn diagnostic_entry_end(&mut self) {
        if let Some(d) = &mut self.diagnostic {
            d.seed_by.pop();
        }
    }
    /// ROOTS2: a ⊤ seed into a field of escaped `holder`.
    #[track_caller]
    pub(crate) fn add_top_held(
        &mut self,
        n: NodeId,
        holder: Tok,
        why: impl FnOnce(&Self) -> String,
    ) {
        if let Some(d) = &mut self.diagnostic {
            d.seed_holder.push(holder);
        }
        self.add_top(n, why);
        if let Some(d) = &mut self.diagnostic {
            d.seed_holder.pop();
        }
    }
    /// ROOTS2: the call ids a reason names (`[call N]`, `[call N,M]`).
    pub(crate) fn reason_calls(&self, reason: u32) -> Vec<CallId> {
        let s = self.reasons.get(reason as usize).map_or("", |s| s);
        let Some(i) = s.rfind("[call ") else {
            return Vec::new();
        };
        s[i + 6..]
            .split(']')
            .next()
            .unwrap_or("")
            .split(',')
            .filter_map(|x| x.trim().parse().ok())
            .collect()
    }
    /// ROOTS1: the escape an escape-first record's unknown value came out
    /// of: the token whose escape seeded the ⊤ at its deciding node (first
    /// arrivals walked back to the seed), the holder an escaped accessor was
    /// read from, the function whose throw region reached ESCRAISE. Dump only.
    fn diagnostic_esc_via(&self, t: Tok, e: &EscFirst) -> (Option<Tok>, String) {
        let Some(d) = self.diagnostic.as_ref() else {
            return (None, "null".into());
        };
        let reason = self.reasons.get(e.reason as usize).map_or("", |s| s);
        let tops = |n: NodeId| {
            n != NO_NODE
                && (n as usize) < self.nodes.len()
                && self.nodes[n as usize].pts.contains_tok(TOP)
        };
        // The deciding node: the rule that sank the escape's node, the node
        // itself, the unknown callee of its call; the first holding ⊤.
        // ROOTS2: the receiver of (or a value passed to) a call of an
        // unknown function value escapes because the callee is unknown: the
        // callee decides, not what else the value's node holds. A callee
        // that is an undescribed builtin function is the end itself.
        let callee_first = true; /*ROOTS2-GREEN*/
        let mut callee_dn = None;
        if callee_first
            && (reason.starts_with("receiver of a call of an unknown function value")
                || reason.starts_with("passed to a call of an unknown function value")
                || reason.starts_with("passed to foreign code (a declared extern) [call "))
        {
            for c in self.reason_calls(e.reason) {
                match d.unknown_calls.get(&c) {
                    Some(&(Some(n), true)) if tops(n) => {
                        callee_dn = Some(n);
                        break;
                    }
                    Some(&(n, false)) => {
                        let ct = d.unknown_callee.get(&c).copied();
                        return (
                            None,
                            format!(
                                "{{\"calleeBuiltin\":{},\"at\":{},\"call\":{c},\"atFunction\":{}}}",
                                opt(ct),
                                opt(n),
                                opt(n.and_then(|n| self.diagnostic_owner(n)))
                            ),
                        );
                    }
                    _ => {}
                }
            }
        }
        let dn = callee_dn.or_else(|| {
            [
                e.node.and_then(|n| d.store_top.get(&n).copied()),
                e.node,
                e.call
                    .and_then(|c| d.unknown_calls.get(&c))
                    .and_then(|(n, _)| *n),
            ]
            .into_iter()
            .flatten()
            .find(|&n| tops(n))
        });
        if let Some(n) = dn {
            let (seed, why) = self.diagnostic_root(n);
            let by = d.top_by.get(&seed).copied();
            let entry = by.and_then(|b| self.tok_fn_opt(b));
            return (
                by,
                format!(
                    "{{\"at\":{n},\"seed\":{seed},\"why\":{},\"by\":{},\"entryOf\":{}}}",
                    quote(&why),
                    by.map_or("null".into(), |b| b.to_string()),
                    entry.map_or("null".into(), |f| f.to_string())
                ),
            );
        }
        if reason == "accessor function of a value unknown code holds" {
            for (&n, &o) in &d.acc_src {
                if self.nodes[n as usize].pts.contains_tok(t) {
                    return (Some(o), format!("{{\"accessorOf\":{o}}}"));
                }
            }
        }
        if reason == "thrown into unknown code" {
            for (&n, &f) in &d.raise_by {
                if self.nodes[n as usize].pts.contains_tok(t) {
                    return (Some(f), format!("{{\"raisedBy\":{f}}}"));
                }
            }
        }
        (None, "null".into())
    }
    fn tok_fn_opt(&self, t: Tok) -> Option<FnIdx> {
        Some(self.tok_fn(t)).filter(|&f| f != NO_FN)
    }
    pub(crate) fn diagnostic_predecessor(&mut self, dst: NodeId, src: NodeId, reason: u32) {
        let ruled = src == NO_NODE
            || self
                .reasons
                .get(reason as usize)
                .is_some_and(|s| !s.is_empty());
        if let Some(d) = &mut self.diagnostic {
            if ruled && !d.pred.contains_key(&dst) {
                if let Some(&b) = d.seed_by.last().or(d.escaping.last()) {
                    d.top_by.entry(dst).or_insert(b);
                }
            }
            if let Some(c) = &mut d.census {
                if !c.arrivals.contains_key(&dst) {
                    let inj = c.inject_at.take().filter(|(n, _)| *n == dst);
                    let seq = c.tick();
                    c.arrivals.insert(
                        dst,
                        Arrival {
                            seq,
                            src: if inj.is_some() { NO_NODE } else { src },
                            cause: d.cause_node.unwrap_or(NO_NODE),
                            call: d.cur_call.unwrap_or(u32::MAX),
                            parent: d.escaping.last().copied().unwrap_or(u32::MAX),
                            injected: inj.is_some(),
                            gate: inj.and_then(|(_, g)| g),
                        },
                    );
                }
            }
            d.pred.entry(dst).or_insert_with(|| {
                (
                    src,
                    self.reasons
                        .get(reason as usize)
                        .cloned()
                        .unwrap_or_default(),
                )
            });
        }
    }
    /// The origin text of a ⊤ whose chain has no recorded seed: the node it
    /// ended at (its label) and how the chain broke. `ledger::classify`
    /// reads it as `untraced-top`; the ledger reports the labels.
    fn untraced(&self, n: NodeId, what: &str) -> String {
        let label = self.labels.get(n as usize).copied().unwrap_or("");
        format!("untraced: {what} at {label}")
    }

    /// The ⊤-holding nodes with a copy edge into each node (built once per
    /// model, only for a chain that has no recorded arrival).
    fn top_predecessors(&self) -> &FxHashMap<NodeId, Vec<NodeId>> {
        let d = self.diagnostic.as_ref().expect("a diagnostic model");
        d.top_in.get_or_init(|| {
            let mut m: FxHashMap<NodeId, Vec<NodeId>> = FxHashMap::default();
            for (s, v) in self.nodes.iter().enumerate() {
                if v.pts.contains_tok(TOP) {
                    for &b in &v.succ {
                        m.entry(b).or_default().push(s as NodeId);
                    }
                }
            }
            for v in m.values_mut() {
                v.sort_unstable();
                v.dedup();
            }
            m
        })
    }

    fn diagnostic_root(&self, start: NodeId) -> (NodeId, String) {
        let Some(d) = &self.diagnostic else {
            return (start, String::new());
        };
        let mut n = start;
        let mut seen = BTreeSet::new();
        // The node that led the walk to `n`.
        let mut prev: Option<NodeId> = None;
        // An instance slot with no recorded arrival holds what its
        // summary's node holds (a slot without one, `NO_NODE`, ends here).
        let summary = |n: NodeId| {
            d.inst_orig.get(&n).copied().filter(|&o| {
                o != n
                    && self
                        .nodes
                        .get(o as usize)
                        .is_some_and(|v| v.pts.contains_tok(TOP))
            })
        };
        // Where the first arrival is not recorded (a set adopted whole, a
        // seed copied from a summary, an edge added before the value): the
        // lowest ⊤-holding node with a copy edge into `at` that the walk has
        // not been through holds it as well.
        let other = |at: NodeId, seen: &BTreeSet<NodeId>| {
            self.top_predecessors()
                .get(&at)
                .and_then(|v| v.iter().copied().find(|s| !seen.contains(s)))
        };
        loop {
            if !seen.insert(n) {
                // A chain that came back to a node: leave through another
                // predecessor of the node that led here.
                match prev.and_then(|p| other(p, &seen).map(|o| (p, o))) {
                    Some((p, o)) => {
                        n = o;
                        prev = Some(p);
                        continue;
                    }
                    None => return (n, "cycle".into()),
                }
            }
            if let Some(why) = d.seeds.get(&n) {
                return (n, why.clone());
            }
            let Some((src, why)) = d.pred.get(&n) else {
                if let Some(o) = summary(n) {
                    prev = Some(n);
                    n = o;
                    continue;
                }
                match other(n, &seen) {
                    Some(o) => {
                        prev = Some(n);
                        n = o;
                        continue;
                    }
                    None => return (n, self.untraced(n, "no arrival recorded")),
                }
            };
            if !why.is_empty() {
                return (n, why.clone());
            }
            if *src == NO_NODE || !self.nodes[*src as usize].pts.contains_tok(TOP) {
                if let Some(o) = summary(n) {
                    prev = Some(n);
                    n = o;
                    continue;
                }
                match other(n, &seen) {
                    Some(o) => {
                        prev = Some(n);
                        n = o;
                        continue;
                    }
                    None => {
                        let what = if *src == NO_NODE {
                            "arrival outside a rule"
                        } else {
                            "source no longer holds it"
                        };
                        return (n, self.untraced(n, what));
                    }
                }
            }
            prev = Some(n);
            n = *src;
        }
    }

    /// A summary instance keeps its template call identity; a call the
    /// solver makes for a program call (a builtin calling a callback, a
    /// bound target) reports that program call (`Model::solver_call`).
    /// `CallSite::site` is an allocation context, and synthetic protocol
    /// calls may use zero: it must never be used to attribute their callees
    /// to source call zero.
    pub(crate) fn diagnostic_source_call(&self, call: CallId) -> Option<CallId> {
        let d = self.diagnostic.as_ref()?;
        let mut c = call;
        loop {
            if d.source_calls.contains(&c) {
                return Some(c);
            }
            // Each step goes to an earlier call: the template's, or the one
            // the solver made this call for.
            let next = *self
                .sum
                .tmpl_of
                .get(&c)
                .or_else(|| self.sum.origin.get(&c))?;
            if next >= c {
                return None;
            }
            c = next;
        }
    }
    /// The function a node's rules run for: its body's owner, or the
    /// function of the run (instance or shared run) it belongs to.
    pub(crate) fn diagnostic_owner(&self, n: NodeId) -> Option<FnIdx> {
        if n == NO_NODE || n as usize >= self.nodes.len() {
            return None;
        }
        let f = self.node_fn[n as usize];
        if f != NO_FN {
            return Some(f);
        }
        let fr = self.nodes[n as usize].frame;
        if fr == 0 {
            None
        } else if fr & FN_RUN != 0 {
            Some(fr & !FN_RUN)
        } else {
            self.sum.insts.get((fr - 1) as usize).map(|i| i.f)
        }
    }
    fn diagnostic_call_owner(&self, call: Option<CallId>) -> Option<FnIdx> {
        let c = call?;
        let cs = self.calls.get(c as usize)?;
        self.diagnostic_owner(cs.ret).or_else(|| {
            let src = self.diagnostic_source_call(c)?;
            self.diagnostic_owner(self.calls.get(src as usize)?.ret)
        })
    }
    fn diagnostic_sink_cause(&self, n: Option<NodeId>) -> Option<Cause> {
        let d = self.diagnostic.as_ref()?;
        let s = d.sink_by.get(&n?)?;
        if let Some(t) = s.by {
            return Some(Cause::Tok(t));
        }
        if let Some(f) = self.diagnostic_call_owner(s.call) {
            return Some(Cause::Fn(f));
        }
        (s.gen_fn != NO_FN).then_some(Cause::Fn(s.gen_fn))
    }
    /// The operation an escape attempt now belongs to.
    fn diagnostic_escape_cause(&self) -> Cause {
        let Some(d) = self.diagnostic.as_ref() else {
            return Cause::Unknown;
        };
        if let Some(f) = d.cause_node.and_then(|n| self.diagnostic_owner(n)) {
            return Cause::Fn(f);
        }
        if let Some(&t) = d.escaping.last() {
            return Cause::Tok(t);
        }
        if let Some(c) = self.diagnostic_sink_cause(d.cause_node) {
            return c;
        }
        if let Some(f) = self.diagnostic_call_owner(d.cur_call) {
            return Cause::Fn(f);
        }
        if self.cur_fn != NO_FN {
            return Cause::Fn(self.cur_fn);
        }
        Cause::Unknown
    }
    /// The operation a transfer into a body (by `call`) belongs to.
    fn diagnostic_reach_cause(&self, call: Option<CallId>) -> Cause {
        let Some(d) = self.diagnostic.as_ref() else {
            return Cause::Unknown;
        };
        if let Some(f) = self.diagnostic_call_owner(call) {
            return Cause::Fn(f);
        }
        if let Some(&t) = d.escaping.last() {
            return Cause::Tok(t);
        }
        if let Some(f) = d.cause_node.and_then(|n| self.diagnostic_owner(n)) {
            return Cause::Fn(f);
        }
        if let Some(c) = self.diagnostic_sink_cause(d.cause_node) {
            return c;
        }
        if self.cur_fn != NO_FN {
            return Cause::Fn(self.cur_fn);
        }
        Cause::Unknown
    }
    /// Escape of `t` begins: the cause of this attempt, and of its first
    /// escape when it takes effect.
    pub(crate) fn diagnostic_escape_begin(&mut self, t: Tok, reason: u32) -> Option<EscFirst> {
        self.diagnostic.as_ref()?;
        let was = self.is_escaped(t);
        let cause = self.diagnostic_escape_cause();
        // ROOTS2: the call the reason names, else the current one.
        let rc = self.reason_calls(reason).first().copied();
        let d = self.diagnostic.as_mut()?;
        d.esc_causes.insert((t, cause));
        if let Some(c) = &mut d.census {
            c.escapes.insert((
                t,
                d.cause_node.unwrap_or(NO_NODE),
                d.cur_call.unwrap_or(u32::MAX),
                d.escaping.last().copied().unwrap_or(u32::MAX),
                reason,
                c.active_gate,
            ));
        }
        let seq = if was {
            None
        } else {
            d.census.as_mut().map(|c| c.tick())
        };
        let cand = (!was).then(|| EscFirst {
            reason,
            cause,
            call: rc.or(d.cur_call),
            node: d.cause_node,
            seq,
        });
        d.escaping.push(t);
        cand
    }
    pub(crate) fn diagnostic_escape_end(&mut self, t: Tok, cand: Option<EscFirst>) {
        let now = self.is_escaped(t);
        let Some(d) = self.diagnostic.as_mut() else {
            return;
        };
        d.escaping.pop();
        if let Some(c) = cand.filter(|_| now) {
            d.esc_first.entry(t).or_insert(c);
            // Diagnostic (`PERRY_WPF_STOP_AFTER_ESCAPES=N`): the compile's
            // pass ends after its Nth first escape; the dump holds what
            // was collected so far (`aborted` true, nothing claimed).
            static STOP: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
            let stop = *STOP.get_or_init(|| {
                std::env::var("PERRY_WPF_STOP_AFTER_ESCAPES")
                    .ok()
                    .and_then(|v| v.parse().ok())
                    .unwrap_or(0)
            });
            if stop != 0 && d.esc_first.len() >= stop && self.act.as_ref().is_some_and(|a| a.fixed)
            {
                self.aborted = true;
            }
        }
    }
    /// Marks `t` escaped (`mark_use`) by operation `why`; the dump names
    /// the first one per parameter marker (UEB census, dump only).
    pub(crate) fn mark_escape_why(&mut self, t: Tok, why: &dyn Fn(&Self) -> String) {
        if self.diagnostic.is_none() {
            return self.mark_use(t, crate::model::MARK_ESCAPE);
        }
        let w = why(self);
        self.diagnostic.as_mut().unwrap().esc_ctx.push(w);
        self.mark_use(t, crate::model::MARK_ESCAPE);
        self.diagnostic.as_mut().unwrap().esc_ctx.pop();
    }
    pub(crate) fn diagnostic_sink(&mut self, n: NodeId, reason: u32) {
        let gen_fn = self.cur_fn;
        if let Some(d) = self.diagnostic.as_mut() {
            let s = SinkBy {
                by: d.escaping.last().copied(),
                call: d.cur_call,
                gen_fn,
            };
            d.sink_by.entry(n).or_insert(s);
            if let Some(c) = &mut d.census {
                c.sinks.insert((
                    n,
                    d.cause_node.unwrap_or(NO_NODE),
                    d.cur_call.unwrap_or(u32::MAX),
                    d.escaping.last().copied().unwrap_or(u32::MAX),
                    reason,
                    c.active_gate,
                ));
            }
        }
    }
    /// A transfer reached the body of `f` (`call`: `u32::MAX` for none).
    pub(crate) fn diagnostic_reach(&mut self, f: FnIdx, kind: &'static str, call: CallId) {
        if self.diagnostic.is_none() {
            return;
        }
        let call = (call != u32::MAX).then_some(call);
        let cause = self.diagnostic_reach_cause(call);
        if let Some(d) = self.diagnostic.as_mut() {
            d.reach.entry((f, kind, cause)).or_insert(call);
        }
    }
    pub(crate) fn diagnostic_callee(&mut self, call: CallId, tok: Tok) {
        if let Some(d) = self.diagnostic.as_mut() {
            d.cur_call = Some(call);
        }
        let Some(source) = self.diagnostic_source_call(call) else {
            return;
        };
        self.diagnostic
            .as_mut()
            .unwrap()
            .raw
            .entry(source)
            .or_default()
            .insert(tok);
    }
    pub(crate) fn diagnostic_builtin(&mut self, call: CallId, name: impl FnOnce(&Self) -> String) {
        let Some(source) = self.diagnostic_source_call(call) else {
            return;
        };
        let name = name(self);
        self.diagnostic
            .as_mut()
            .unwrap()
            .builtins
            .entry(source)
            .or_default()
            .insert(name);
    }
}

impl Gen<'_> {
    pub(crate) fn diagnostic_expr(&mut self, fx: &Fx, e: &Expr, result: NodeId) {
        let Some(d) = &mut self.diagnostic else {
            return;
        };
        let get = |e: &Expr| d.values.get(&(e as *const Expr as usize)).copied();
        let (start, end, kind, key, receiver, index, callee) = match e {
            Expr::PropertyGet {
                object,
                property,
                byte_offset,
                byte_end,
            } => (
                *byte_offset,
                *byte_end,
                "property",
                property.clone(),
                get(object),
                None,
                None,
            ),
            Expr::IndexGet {
                object,
                index,
                element_offset: _,
                byte_offset,
                byte_end,
            } => (
                *byte_offset,
                *byte_end,
                "element",
                "[]".into(),
                get(object),
                get(index),
                None,
            ),
            Expr::Call {
                callee,
                byte_offset,
                byte_end,
                ..
            }
            | Expr::CallSpread {
                callee,
                byte_offset,
                byte_end,
                ..
            } => {
                let (recv, idx, key) = match callee.as_ref() {
                    Expr::PropertyGet {
                        object, property, ..
                    } => (get(object), None, property.clone()),
                    Expr::IndexGet { object, index, .. } => (get(object), get(index), "[]".into()),
                    _ => (None, None, "()".into()),
                };
                (
                    *byte_offset,
                    *byte_end,
                    if perry_hir::tdz_check::is_dead_zone_op(e) {
                        "tdz-check"
                    } else {
                        "value-call"
                    },
                    key,
                    recv,
                    idx,
                    get(callee),
                )
            }
            Expr::PropertySet {
                object,
                property,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "write",
                property.clone(),
                get(object),
                None,
                None,
            ),
            Expr::PutValueSet {
                target,
                key,
                byte_offset,
                byte_end,
                ..
            } => match key.as_ref() {
                Expr::String(k) => (
                    *byte_offset,
                    *byte_end,
                    "write",
                    k.clone(),
                    get(target),
                    None,
                    None,
                ),
                _ => (
                    *byte_offset,
                    *byte_end,
                    "element-write",
                    "[]".into(),
                    get(target),
                    get(key),
                    None,
                ),
            },
            Expr::PropertyUpdate {
                object,
                property,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "update",
                property.clone(),
                get(object),
                None,
                None,
            ),
            Expr::IndexSet {
                object,
                index,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "element-write",
                "[]".into(),
                get(object),
                get(index),
                None,
            ),
            Expr::IndexUpdate {
                object,
                index,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "element-update",
                "[]".into(),
                get(object),
                get(index),
                None,
            ),
            Expr::New {
                class_name,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "new",
                class_name.clone(),
                None,
                None,
                None,
            ),
            Expr::NewDynamic {
                callee,
                byte_offset,
                byte_end,
                ..
            }
            | Expr::NewDynamicSpread {
                callee,
                byte_offset,
                byte_end,
                ..
            } => (
                *byte_offset,
                *byte_end,
                "new",
                "new".into(),
                None,
                None,
                get(callee),
            ),
            _ => {
                d.values.insert(e as *const Expr as usize, result);
                return;
            }
        };
        // Namespace lowering may not walk the syntactic receiver as an expression.
        let receiver = receiver.or_else(|| {
            self.read_sites
                .iter()
                .rev()
                .find(|s| s.module == fx.module && s.byte_offset == start && s.func == fx.f)
                .map(|s| s.recv)
        });
        let namespace = receiver.is_some_and(|n| d.namespace_receivers.contains(&n));
        let origin = if namespace {
            if end == 0 {
                "synthesized-namespace"
            } else {
                "namespace"
            }
        } else if start == 0 {
            // No source position: a lowering gap, not a kind of site.
            "unlocated"
        } else if end == 0 {
            "transformed"
        } else {
            "source"
        };
        d.sites.push(Site {
            module: fx.module,
            function: fx.f,
            start,
            end,
            kind,
            key,
            origin,
            receiver,
            index,
            callee,
            result,
            call: d.calls.get(&result).copied(),
            addr: e as *const Expr as usize,
        });
        d.values.insert(e as *const Expr as usize, result);
    }
}

/// The HIR sites this analysis recorded: address, module path, kind, start.
pub(crate) fn recorded(g: &Gen) -> Vec<(usize, String, &'static str, u32)> {
    g.diagnostic.as_ref().map_or_else(Vec::new, |d| {
        d.sites
            .iter()
            .map(|s| {
                (
                    s.addr,
                    g.modules[s.module as usize].0.to_owned(),
                    s.kind,
                    s.start,
                )
            })
            .collect()
    })
}

pub(crate) fn quote(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c < ' ' => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}
fn nums<T: std::fmt::Display>(v: impl IntoIterator<Item = T>) -> String {
    format!(
        "[{}]",
        v.into_iter()
            .map(|x| x.to_string())
            .collect::<Vec<_>>()
            .join(",")
    )
}
fn opt(n: Option<u32>) -> String {
    n.map_or_else(|| "null".into(), |n| n.to_string())
}
fn strings(v: impl IntoIterator<Item = String>) -> String {
    format!(
        "[{}]",
        v.into_iter()
            .map(|x| quote(&x))
            .collect::<Vec<_>>()
            .join(",")
    )
}
